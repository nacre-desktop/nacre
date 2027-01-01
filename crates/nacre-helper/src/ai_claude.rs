//! Native Claude Code launcher and bounded reader for its local session JSONL.
use crate::{ai_core, Error, Result};
use serde_json::{json, Value};
use std::os::unix::{fs::OpenOptionsExt, process::CommandExt};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    io::{Read, Seek, SeekFrom},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    time::Duration,
};

const MAX_FILE: u64 = 64 * 1024 * 1024;
const MAX_LINE: usize = 4 * 1024 * 1024;
/// Transcripts above MAX_FILE are read as a head window (start folder, first
/// prompt) plus a tail window (recent messages, titles, last prompt).
const HEAD_WINDOW: u64 = 4 * 1024 * 1024;
const TAIL_WINDOW: u64 = 32 * 1024 * 1024;
/// The launcher list needs only the start (folder, first prompt) and the newest
/// records (titles are re-appended near the end, plus working state), so it reads
/// small windows: whole transcripts cost seconds on a multi-GB corpus.
const LIST_HEAD_WINDOW: u64 = 512 * 1024;
const LIST_TAIL_WINDOW: u64 = 1024 * 1024;
const MAX_SESSIONS: usize = 500;
const MAX_OUTPUT: usize = 1024 * 1024;
const MAX_ROSTER: u64 = 1024 * 1024;
/// A prompt/progress record without a tool in flight is no longer considered
/// active after this much transcript silence (for example, after a crash).
const WORKING_STALE_AFTER: Duration = Duration::from_secs(5 * 60);
/// Post-turn ephemeral records are short-lived activity hints; expire them
/// quickly so a single idle-transition record cannot keep a chat active.
const EPHEMERAL_WORKING_STALE_AFTER: Duration = Duration::from_secs(30);
const HELP: &str = "usage: nacre-ai-claude [-h] [--project PROJECT] [--path PATH]\n                       [--account ACCOUNT] [--thread-id THREAD_ID]\n                       [--chat-directory] [--tmux]\n                       {new,resume,list,login}\n\nLaunch Claude tasks and read native session metadata using Anthropic's SDK.\n\npositional arguments:\n  {new,resume,list,login}\n\noptions:\n  -h, --help            show this help message and exit\n  --project PROJECT\n  --path PATH\n  --account ACCOUNT\n  --thread-id THREAD_ID\n  --chat-directory\n  --tmux\n";

fn err(message: impl Into<String>) -> Error {
    message.into().into()
}
fn home() -> Result<PathBuf> {
    env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| err("HOME is not set"))
}
pub(crate) fn executable(name: &str) -> Option<PathBuf> {
    env::split_paths(&env::var_os("PATH")?)
        .map(|path| path.join(name))
        .find(|path| {
            path.is_file()
                && nix::unistd::access(path.as_path(), nix::unistd::AccessFlags::X_OK).is_ok()
        })
}
fn valid_id(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(i, b)| {
            if [8, 13, 18, 23].contains(&i) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}
fn sanitized(path: &str) -> String {
    let mut name: String = path
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    if name.len() > 200 {
        let hash = path
            .chars()
            .fold(0i32, |hash, c| hash.wrapping_mul(31).wrapping_add(c as i32));
        let mut number = hash.unsigned_abs();
        let mut digits = Vec::new();
        loop {
            digits.push(b"0123456789abcdefghijklmnopqrstuvwxyz"[(number % 36) as usize] as char);
            number /= 36;
            if number == 0 {
                break;
            }
        }
        name.truncate(200);
        name.push('-');
        name.extend(digits.into_iter().rev());
    }
    name
}
/// A session belongs to `directory` when its FIRST recorded cwd is that folder.
/// Later records may run elsewhere (extra working folders, `cd` into a repo), so
/// only the start folder proves ownership; every cwd must still be absolute.
fn started_in(records: &[Value], directory: &Path) -> bool {
    let mut cwds = records
        .iter()
        .filter_map(|record| record.get("cwd").and_then(Value::as_str))
        .peekable();
    let first_matches = cwds.peek().is_none_or(|first| {
        normalized_workspace(Path::new(first)) == normalized_workspace(directory)
    });
    first_matches && cwds.all(|cwd| Path::new(cwd).is_absolute())
}
/// Scripted runs (`claude -p`, the SDK) are not chats anyone reopens.
fn scripted(records: &[Value]) -> bool {
    records
        .iter()
        .find_map(|record| record.get("entrypoint").and_then(Value::as_str))
        .is_some_and(|entrypoint| entrypoint.starts_with("sdk"))
}
fn normalized_workspace(directory: &Path) -> PathBuf {
    use unicode_normalization::UnicodeNormalization;
    let resolved = fs::canonicalize(directory).unwrap_or_else(|_| directory.to_path_buf());
    PathBuf::from(resolved.to_string_lossy().nfc().collect::<String>())
}
pub(crate) fn project_directory(config: &Path, directory: &Path) -> PathBuf {
    let projects = config.join("projects");
    let name = sanitized(&normalized_workspace(directory).to_string_lossy());
    let exact = projects.join(&name);
    if exact.is_dir() || name.len() <= 200 {
        return exact;
    }
    // Bun and SDK hashes can differ. Accept a unique prefix, then check the
    // recorded cwd before exposing data; ambiguous prefixes fail closed.
    let prefix = format!("{}-", &name[..200]);
    let candidates: Vec<_> = fs::read_dir(&projects)
        .into_iter()
        .flatten()
        .flatten()
        .take(4096)
        .filter(|entry| {
            entry.file_type().is_ok_and(|kind| kind.is_dir())
                && entry.file_name().to_string_lossy().starts_with(&prefix)
        })
        .map(|entry| entry.path())
        .take(2)
        .collect();
    if candidates.len() == 1 {
        candidates[0].clone()
    } else {
        exact
    }
}
fn reject_linked_ancestors(path: &Path) -> Result<()> {
    for ancestor in path.ancestors() {
        match fs::symlink_metadata(ancestor) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(err("Linked Claude session directories are not supported"));
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(err("Could not inspect Claude session directories")),
        }
    }
    Ok(())
}
fn read_file(path: &Path) -> Result<Option<Vec<u8>>> {
    read_file_limited(path, MAX_FILE)
}
fn open_private(path: &Path) -> Result<Option<(fs::File, u64)>> {
    reject_linked_ancestors(path)?;
    let file = match fs::OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK)
        .open(path)
    {
        Ok(value) => value,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(err("Could not inspect Claude session data")),
    };
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.file_type().is_symlink() || metadata.nlink() != 1 {
        return Err(err("Claude session data is not a private regular file"));
    }
    Ok(Some((file, metadata.len())))
}
fn read_file_limited(path: &Path, limit: u64) -> Result<Option<Vec<u8>>> {
    let Some((file, len)) = open_private(path)? else {
        return Ok(None);
    };
    if len > limit {
        return Err(err("Claude session data exceeds the size limit"));
    }
    let mut bytes = Vec::with_capacity(len as usize);
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| err("Could not read Claude session data"))?;
    if bytes.len() as u64 > limit {
        return Err(err("Claude session data exceeds the size limit"));
    }
    Ok(Some(bytes))
}
/// Whole transcript up to `whole`; above it, the head and tail windows joined on
/// line boundaries, so long-running chats stay listed and loadable.
fn read_transcript(
    path: &Path,
    whole: u64,
    head_window: u64,
    tail_window: u64,
) -> Result<Option<Vec<u8>>> {
    let Some((mut file, len)) = open_private(path)? else {
        return Ok(None);
    };
    let read_error = |_| err("Could not read Claude session data");
    if len <= whole {
        let mut bytes = Vec::with_capacity(len as usize);
        file.take(whole)
            .read_to_end(&mut bytes)
            .map_err(read_error)?;
        return Ok(Some(bytes));
    }
    let mut head = Vec::new();
    (&mut file)
        .take(head_window)
        .read_to_end(&mut head)
        .map_err(read_error)?;
    head.truncate(head.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1));
    file.seek(SeekFrom::Start(len.saturating_sub(tail_window)))
        .map_err(read_error)?;
    let mut tail = Vec::new();
    file.take(tail_window)
        .read_to_end(&mut tail)
        .map_err(read_error)?;
    let start = tail
        .iter()
        .position(|b| *b == b'\n')
        .map_or(tail.len(), |i| i + 1);
    head.extend_from_slice(&tail[start..]);
    Ok(Some(head))
}
fn valid_schema_marker(value: &Value) -> bool {
    for marker in ["schemaVersion", "formatVersion"] {
        if let Some(version) = value.get(marker) {
            if version.as_u64() != Some(1) {
                return false;
            }
        }
    }
    // Claude's JSONL `version` is a provider release string (such as 2.1.29).
    true
}
fn jsonl(path: &Path) -> Vec<Value> {
    jsonl_windows(path, MAX_FILE, HEAD_WINDOW, TAIL_WINDOW)
}
fn jsonl_windows(path: &Path, whole: u64, head_window: u64, tail_window: u64) -> Vec<Value> {
    let Ok(Some(bytes)) = read_transcript(path, whole, head_window, tail_window) else {
        return Vec::new();
    };
    let mut records = Vec::new();
    for line in bytes
        .split(|b| *b == b'\n')
        .filter(|line| !line.is_empty() && line.len() <= MAX_LINE)
    {
        let Ok(value) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        if !value.is_object() {
            continue;
        }
        if !valid_schema_marker(&value) {
            return Vec::new();
        }
        records.push(value);
    }
    records
}
fn transcript_working(records: &[Value], modified: Option<std::time::SystemTime>) -> bool {
    let (mut awaiting_reply, mut terminal_seen, mut post_turn_ephemeral, mut tools_in_flight) =
        (false, false, false, BTreeSet::<String>::new());
    // Newest conversational record's time; metadata writes never refresh it.
    let mut activity = None::<std::time::SystemTime>;
    for record in records {
        let kind = record.get("type").and_then(Value::as_str);
        // Compaction summaries and meta notes are not prompts awaiting a reply.
        let skipped = ["isMeta", "isCompactSummary", "isVisibleInTranscriptOnly"]
            .iter()
            .any(|flag| record[*flag] == true);
        if skipped
            || !matches!(
                kind,
                Some("user" | "assistant" | "progress" | "hook_progress" | "hook" | "ephemeral")
            )
        {
            continue;
        }
        if let Some(time) = record["timestamp"]
            .as_str()
            .and_then(|text| chrono::DateTime::parse_from_rfc3339(text).ok())
            .map(std::time::SystemTime::from)
        {
            activity = activity.max(Some(time));
        }
        match kind {
            Some("user") => {
                let interrupted = content_text(&record["message"])
                    .trim_start()
                    .starts_with("[Request interrupted by user");
                let blocks = record["message"]["content"].as_array();
                let mut tool_result = false;
                if let Some(blocks) = blocks {
                    for block in blocks {
                        match block["type"].as_str() {
                            Some("tool_result") => {
                                tool_result = true;
                                if let Some(id) = block["tool_use_id"].as_str() {
                                    tools_in_flight.remove(id);
                                }
                            }
                            Some("text")
                                if block["text"]
                                    .as_str()
                                    .is_some_and(|text| !text.trim().is_empty()) =>
                            {
                                awaiting_reply = true;
                            }
                            _ => {}
                        }
                    }
                } else if record["message"]["content"]
                    .as_str()
                    .is_some_and(|text| !text.trim().is_empty())
                {
                    awaiting_reply = true;
                }
                if tool_result {
                    awaiting_reply = true;
                }
                if interrupted {
                    // The turn was cancelled: nothing is pending or in flight.
                    awaiting_reply = false;
                    tools_in_flight.clear();
                }
            }
            Some("assistant") => {
                post_turn_ephemeral = false;
                let blocks = record["message"]["content"].as_array();
                let mut has_tool_use = false;
                if let Some(blocks) = blocks {
                    for block in blocks {
                        if block["type"] == "tool_use" {
                            has_tool_use = true;
                            if let Some(id) = block["id"].as_str() {
                                tools_in_flight.insert(id.to_owned());
                            }
                        }
                    }
                }
                if has_tool_use {
                    awaiting_reply = true;
                } else {
                    // A null stop reason is an intermediate/partial message.
                    // Older records omit the field and represent complete turns.
                    let stop_reason = record["message"].get("stop_reason");
                    let turn_ended = stop_reason.is_none()
                        || stop_reason
                            .is_some_and(|reason| !reason.is_null() && reason != "tool_use");
                    awaiting_reply = !turn_ended;
                    if turn_ended {
                        terminal_seen = true;
                        // The bounded reader can omit an older tool result.
                        // A completed turn is authoritative even across that gap.
                        tools_in_flight.clear();
                    }
                }
            }
            Some("progress" | "hook_progress" | "hook") => awaiting_reply = true,
            Some("ephemeral") => post_turn_ephemeral = terminal_seen,
            _ => {}
        }
    }
    if !tools_in_flight.is_empty() {
        return true;
    }
    // File mtime only when no conversational record carries a timestamp.
    let activity = activity.or(modified);
    if !awaiting_reply {
        return post_turn_ephemeral
            && activity
                .and_then(|time| time.elapsed().ok())
                .is_some_and(|age| age <= EPHEMERAL_WORKING_STALE_AFTER);
    }
    activity
        .and_then(|time| time.elapsed().ok())
        .is_some_and(|age| age <= WORKING_STALE_AFTER)
}
fn content_text(message: &Value) -> String {
    match message.get("content") {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(blocks)) => blocks
            .iter()
            .filter(|block| block.get("type").and_then(Value::as_str) == Some("text"))
            .filter_map(|block| block.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}
fn valid_session_records(records: &[Value], session_id: &str) -> bool {
    if records
        .first()
        .is_some_and(|record| record.get("isSidechain").and_then(Value::as_bool) == Some(true))
    {
        return false;
    }
    records.iter().any(|record| {
        matches!(
            record.get("type").and_then(Value::as_str),
            Some("user" | "assistant")
        ) && record
            .get("sessionId")
            .and_then(Value::as_str)
            .is_none_or(|id| id == session_id)
            && record.get("isMeta").and_then(Value::as_bool) != Some(true)
            && record
                .get("uuid")
                .and_then(Value::as_str)
                .is_some_and(valid_id)
            && record.get("message").and_then(Value::as_object).is_some()
            && !content_text(&record["message"]).trim().is_empty()
    })
}
fn active_chain(records: &[Value]) -> Vec<&Value> {
    if !records
        .iter()
        .any(|record| record.get("parentUuid").is_some())
    {
        return records.iter().collect();
    }
    let nodes: BTreeMap<_, _> = records
        .iter()
        .enumerate()
        .filter_map(|(i, row)| {
            row.get("uuid")
                .and_then(Value::as_str)
                .filter(|id| valid_id(id))
                .map(|id| (id, i))
        })
        .collect();
    let parents: BTreeSet<_> = records
        .iter()
        .filter_map(|row| row.get("parentUuid").and_then(Value::as_str))
        .collect();
    let mut leaves = Vec::new();
    for (&id, &index) in &nodes {
        if parents.contains(id) {
            continue;
        }
        let mut current = Some(index);
        let mut seen = BTreeSet::new();
        while let Some(i) = current {
            if !seen.insert(i) {
                break;
            }
            let row = &records[i];
            if matches!(row["type"].as_str(), Some("user" | "assistant")) {
                if row["isSidechain"] != true
                    && row["isMeta"] != true
                    && row["teamName"].as_str().is_none_or(str::is_empty)
                {
                    leaves.push(i);
                }
                break;
            }
            current = row["parentUuid"]
                .as_str()
                .and_then(|id| nodes.get(id))
                .copied();
        }
    }
    let mut current = leaves.into_iter().max();
    let mut selected = BTreeSet::new();
    while let Some(i) = current {
        if !selected.insert(i) {
            return Vec::new();
        }
        current = records[i]["parentUuid"]
            .as_str()
            .and_then(|id| nodes.get(id))
            .copied();
    }
    // Parallel content blocks share the response's message.id. Preserve text
    // siblings of selected responses while excluding abandoned conversation forks.
    let responses: BTreeSet<_> = selected
        .iter()
        .filter_map(|&i| {
            (records[i]["type"] == "assistant")
                .then(|| records[i]["message"]["id"].as_str())
                .flatten()
        })
        .collect();
    records
        .iter()
        .enumerate()
        .filter_map(|(i, row)| {
            (selected.contains(&i)
                || row["type"] == "assistant"
                    && row["message"]["id"]
                        .as_str()
                        .is_some_and(|id| responses.contains(id)))
            .then_some(row)
        })
        .collect()
}
fn message_rows(records: &[Value], session_id: &str) -> Vec<Value> {
    if !valid_session_records(records, session_id) {
        return Vec::new();
    }
    active_chain(records)
        .into_iter()
        .filter_map(|record| {
            let role = record.get("type")?.as_str()?;
            if role != "user" && role != "assistant" {
                return None;
            }
            if record
                .get("sessionId")
                .and_then(Value::as_str)
                .is_some_and(|id| id != session_id)
                || record.get("isSidechain").and_then(Value::as_bool) == Some(true)
                || record.get("isMeta").and_then(Value::as_bool) == Some(true)
                || record
                    .get("teamName")
                    .and_then(Value::as_str)
                    .is_some_and(|name| !name.is_empty())
            {
                return None;
            }
            let uuid = record.get("uuid")?.as_str()?;
            if !valid_id(uuid) {
                return None;
            }
            let message = record.get("message")?;
            if message
                .get("role")
                .and_then(Value::as_str)
                .is_some_and(|value| value != role)
            {
                return None;
            }
            let text = content_text(message);
            (!text.trim().is_empty()).then(|| json!({"id":uuid,"role":role,"text":text}))
        })
        .collect()
}

/// Return the final 300 user/assistant messages from one validated session.
/// `directory` is the Claude project cwd used by the SDK's sanitized layout.
pub fn messages(config: &Path, session_id: &str, directory: &Path) -> Result<Vec<Value>> {
    if !valid_id(session_id) || !directory.is_absolute() || !config.is_absolute() {
        return Err(err("Invalid Claude session reference"));
    }
    let project = project_directory(config, directory);
    let path = project.join(format!("{session_id}.jsonl"));
    reject_linked_ancestors(&project)?;
    let records = jsonl(&path);
    if !started_in(&records, directory) {
        return Err(err(
            "Claude session directory does not match its recorded workspace",
        ));
    }
    let rows = message_rows(&records, session_id);
    Ok(rows
        .into_iter()
        .rev()
        .take(300)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect())
}

fn index_entries(project: &Path) -> Result<Option<Vec<Value>>> {
    let Some(bytes) = read_file(&project.join("sessions-index.json"))? else {
        return Ok(None);
    };
    let index: Value =
        serde_json::from_slice(&bytes).map_err(|_| err("Malformed Claude session index"))?;
    if index
        .get("version")
        .is_some_and(|version| version.as_u64() != Some(1))
    {
        return Err(err("Unsupported Claude session index version"));
    }
    for marker in ["schemaVersion", "formatVersion"] {
        if index
            .get(marker)
            .is_some_and(|version| version.as_u64() != Some(1))
        {
            return Err(err("Unsupported Claude session index format"));
        }
    }
    let entries = index
        .get("entries")
        .and_then(Value::as_array)
        .ok_or_else(|| err("Malformed Claude session index"))?;
    Ok(Some(entries.clone()))
}
fn session_ids(project: &Path) -> Result<Vec<String>> {
    reject_linked_ancestors(project)?;
    let mut ids = std::collections::BTreeSet::new();
    match index_entries(project) {
        Ok(Some(entries)) => ids.extend(
            entries
                .iter()
                .filter_map(|entry| entry.get("sessionId").and_then(Value::as_str))
                .filter(|id| valid_id(id))
                .map(str::to_owned),
        ),
        Ok(None) => {}
        Err(error)
            if error
                .to_string()
                .contains("Unsupported Claude session index") =>
        {
            return Err(error)
        }
        Err(_) => {} // An index is a cache; malformed data falls back to source files.
    }
    let entries = match fs::read_dir(project) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(ids.into_iter().collect())
        }
        Err(_) => return Err(err("Could not list Claude sessions")),
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str().and_then(|n| n.strip_suffix(".jsonl")) else {
            continue;
        };
        if valid_id(name) {
            ids.insert(name.to_owned());
        }
    }
    Ok(ids.into_iter().collect())
}
fn bounded_output(mut command: Command, timeout: Duration) -> Option<Output> {
    use nix::fcntl::{fcntl, FcntlArg, OFlag};
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    crate::process::restore_child_signals(&mut command);
    let mut child = command.spawn().ok()?;
    let result = (|| {
        let mut stdout = child.stdout.take()?;
        let flags = OFlag::from_bits_truncate(fcntl(&stdout, FcntlArg::F_GETFL).ok()?);
        fcntl(&stdout, FcntlArg::F_SETFL(flags | OFlag::O_NONBLOCK)).ok()?;
        let deadline = std::time::Instant::now() + timeout;
        let mut bytes = Vec::new();
        let mut eof = false;
        loop {
            if std::time::Instant::now() >= deadline {
                return None;
            }
            let mut chunk = [0; 16384];
            match stdout.read(&mut chunk) {
                Ok(0) => eof = true,
                Ok(count) => {
                    if bytes.len() + count > MAX_OUTPUT {
                        return None;
                    }
                    bytes.extend_from_slice(&chunk[..count]);
                    continue;
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted
                    ) => {}
                Err(_) => return None,
            }
            if let Some(status) = child.try_wait().ok()? {
                if eof {
                    return Some(Output {
                        status,
                        stdout: bytes,
                        stderr: Vec::new(),
                    });
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    })();
    // Signal and reap only this command's exact owned child on every path.
    let _ = child.kill();
    let _ = child.wait();
    result
}
fn account_tag(account: &str) -> String {
    if account.is_empty() {
        "default".into()
    } else {
        format!("profile-{account}")
    }
}
fn running_sessions_for(
    project: &str,
    account: &str,
    listing: &str,
) -> std::collections::BTreeMap<String, String> {
    let prefix = format!("ai-{project}-claude-{}-", account_tag(account));
    listing
        .lines()
        .filter_map(|line| {
            let (name, cwd) = line.split_once('\t')?;
            name.starts_with(&prefix)
                .then(|| (name.to_owned(), cwd.to_owned()))
        })
        .collect()
}
fn running_sessions(project: &str, account: &str) -> std::collections::BTreeMap<String, String> {
    if executable("tmux").is_none() {
        return Default::default();
    }
    let mut command = Command::new("tmux");
    command.args([
        "list-panes",
        "-a",
        "-F",
        "#{session_name}\t#{pane_current_path}",
    ]);
    let Some(output) = bounded_output(command, Duration::from_secs(4)) else {
        return Default::default();
    };
    running_sessions_for(project, account, &String::from_utf8_lossy(&output.stdout))
}
fn current_tmux_session() -> Option<String> {
    env::var_os("TMUX")?;
    let mut command = Command::new("tmux");
    command.args(["display-message", "-p", "#{session_name}"]);
    let output = bounded_output(command, Duration::from_secs(2))?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .filter(|name| !name.is_empty())
}
fn matching_running_session(
    project: &str,
    account: &str,
    id: &str,
    path: &Path,
    config: &Path,
    chat_directory: bool,
) -> Result<Option<String>> {
    let running = running_sessions(project, account);
    let suffix = format!("-{id}");
    if let Some(name) = running.keys().find(|name| name.ends_with(&suffix)) {
        return Ok(Some(name.clone()));
    }
    let candidates = running
        .iter()
        .filter(|(_, cwd)| normalized_workspace(Path::new(cwd)) == normalized_workspace(path))
        .map(|(name, _)| name.clone())
        .collect::<Vec<_>>();
    if candidates.is_empty() {
        return Ok(None);
    }
    // Launchers name sessions ...-<thread uuid>, so a UUID-suffixed name that is not the exact match is another chat.
    let candidates = candidates
        .into_iter()
        .filter(|name| {
            !name
                .get(name.len().saturating_sub(36)..)
                .is_some_and(valid_id)
        })
        .collect::<Vec<_>>();
    if candidates.is_empty() {
        return Ok(None);
    }
    let rows = history(config, path, chat_directory, &running).unwrap_or_default();
    let matching_rows = rows
        .iter()
        .filter(|row| {
            row["cwd"].as_str().is_some_and(|cwd| {
                normalized_workspace(Path::new(cwd)) == normalized_workspace(path)
            })
        })
        .collect::<Vec<_>>();
    if candidates.len() == 1 && matching_rows.len() == 1 && matching_rows[0]["id"] == id {
        Ok(Some(candidates[0].clone()))
    } else {
        Err(err("A Claude tmux session is running in this workspace, but its transcript cannot be matched safely. Identify the session and attach manually."))
    }
}
fn project_directories(root: &Path, chat_directory: bool) -> Vec<PathBuf> {
    if chat_directory {
        // Chat folders are 32-hex names; a chat started from inside another chat
        // folder nests one level deeper, so scan two levels (no symlinks followed).
        let mut paths = vec![root.to_path_buf()];
        for child in hex_directories(root) {
            paths.extend(hex_directories(&child));
            paths.push(child);
        }
        paths.extend(ai_core::general_chat_home(root));
        return paths;
    }
    let Some(git) = executable("git") else {
        return vec![root.to_path_buf()];
    };
    let mut command = Command::new(git);
    command.args([
        "-C",
        &root.to_string_lossy(),
        "worktree",
        "list",
        "--porcelain",
    ]);
    let Some(output) = bounded_output(command, Duration::from_secs(5)) else {
        return vec![root.to_path_buf()];
    };
    let paths = parse_worktree_list(&String::from_utf8_lossy(&output.stdout));
    if paths.is_empty() {
        vec![root.to_path_buf()]
    } else {
        paths
    }
}
fn hex_directories(directory: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(directory) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            (entry.file_type().is_ok_and(|kind| kind.is_dir())
                && name
                    .to_str()
                    .is_some_and(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit())))
            .then(|| entry.path())
        })
        .collect()
}
fn parse_worktree_list(listing: &str) -> Vec<PathBuf> {
    listing
        .lines()
        .filter_map(|line| line.strip_prefix("worktree ").map(PathBuf::from))
        .collect()
}
fn first_prompt(records: &[Value]) -> Option<String> {
    let mut command = None;
    for record in records {
        if record["type"] != "user"
            || record["isMeta"] == true
            || record["isCompactSummary"] == true
        {
            continue;
        }
        let content = &record["message"]["content"];
        if content
            .as_array()
            .is_some_and(|blocks| blocks.iter().any(|block| block["type"] == "tool_result"))
        {
            continue;
        }
        let text = content_text(&record["message"]).replace('\n', " ");
        let text = text.trim();
        if let Some((_, rest)) = text.split_once("<command-name>") {
            if command.is_none() {
                command = rest
                    .split_once("</command-name>")
                    .map(|(name, _)| name.to_owned());
            }
            continue;
        }
        if text.is_empty()
            || [
                "<local-command-stdout>",
                "<session-start-hook>",
                "<tick>",
                "<goal>",
                "[Request interrupted by user",
            ]
            .iter()
            .any(|prefix| text.starts_with(prefix))
            || ["ide_opened_file", "ide_selection"].iter().any(|tag| {
                text.starts_with(&format!("<{tag}>")) && text.ends_with(&format!("</{tag}>"))
            })
        {
            continue;
        }
        let truncated: String = text.chars().take(200).collect();
        return Some(if text.chars().count() > 200 {
            format!("{}…", truncated.trim_end())
        } else {
            truncated
        });
    }
    command
}
fn title_from(records: &[Value]) -> Option<String> {
    let mut custom = None;
    let mut ai_title = None;
    let mut summary = None;
    let mut last_prompt = None;
    for record in records {
        if record.get("type").and_then(Value::as_str) == Some("custom-title") {
            if let Some(value) = record.get("customTitle").and_then(Value::as_str) {
                custom = Some(value.to_owned());
            }
        }
        if let Some(value) = record.get("aiTitle").and_then(Value::as_str) {
            ai_title = Some(value.to_owned());
        }
        if let Some(value) = record.get("summary").and_then(Value::as_str) {
            summary = Some(value.to_owned());
        }
        if let Some(value) = record.get("lastPrompt").and_then(Value::as_str) {
            last_prompt = Some(value.to_owned());
        }
    }
    custom
        .filter(|value| !value.is_empty())
        .or(ai_title.filter(|value| !value.is_empty()))
        .or(last_prompt.filter(|value| !value.is_empty()))
        .or(summary.filter(|value| !value.is_empty()))
        .or_else(|| first_prompt(records))
}
fn history(
    config: &Path,
    root: &Path,
    chat_directory: bool,
    running: &std::collections::BTreeMap<String, String>,
) -> Result<Vec<Value>> {
    if !config.join("projects").is_dir() {
        return Ok(Vec::new());
    }
    let roots = project_directories(root, chat_directory);
    let own_home = chat_directory
        .then(|| ai_core::general_chat_home(root))
        .flatten();
    let mut output = std::collections::BTreeMap::<String, Value>::new();
    for directory in &roots {
        let project = project_directory(config, directory);
        let ids = match session_ids(&project) {
            Ok(ids) => ids,
            Err(error)
                if error
                    .to_string()
                    .contains("Unsupported Claude session index") =>
            {
                return Err(error)
            }
            Err(_) => continue,
        };
        let mut candidates: Vec<_> = ids
            .into_iter()
            .filter_map(|id| {
                let path = project.join(format!("{id}.jsonl"));
                let meta = fs::symlink_metadata(&path).ok()?;
                (meta.is_file() && !meta.file_type().is_symlink() && meta.nlink() == 1)
                    .then_some((id, path, meta))
            })
            .collect();
        candidates.sort_by_key(|(_, _, meta)| std::cmp::Reverse(meta.modified().ok()));
        let mut accepted = 0;
        for (id, path, meta) in candidates {
            if accepted >= MAX_SESSIONS {
                break;
            }
            let records = jsonl_windows(
                &path,
                LIST_HEAD_WINDOW + LIST_TAIL_WINDOW,
                LIST_HEAD_WINDOW,
                LIST_TAIL_WINDOW,
            );
            if !valid_session_records(&records, &id) {
                continue;
            }
            if !started_in(&records, directory) {
                continue;
            }
            if own_home.as_ref() == Some(directory) && scripted(&records) {
                continue;
            }
            let title = title_from(&records);
            let mut cwd = None;
            for record in &records {
                if cwd.is_none() {
                    cwd = record.get("cwd").and_then(Value::as_str).map(str::to_owned);
                }
            }
            let Some(title) = title else { continue };
            // Claude Code appends bookkeeping records (bridge-session, system, ...) on
            // reconnect and exit, so the file mtime is not when the chat was last used.
            let last_message = records
                .iter()
                .filter(|record| matches!(record["type"].as_str(), Some("user" | "assistant")))
                .filter_map(|record| {
                    chrono::DateTime::parse_from_rfc3339(record["timestamp"].as_str()?).ok()
                })
                .map(|time| time.timestamp_millis() as f64 / 1000.0)
                .reduce(f64::max);
            let modified = last_message.unwrap_or_else(|| {
                meta.modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as f64 / 1000.0)
                    .unwrap_or(0.0)
            });
            let working = transcript_working(&records, meta.modified().ok());
            let cwd = cwd.unwrap_or_else(|| directory.to_string_lossy().into_owned());
            accepted += 1;
            let row = json!({"id":id,"title":title,"updated_at":modified,"cwd":cwd,"state":"saved","session":null,"agent":"claude","_working":working});
            if output
                .get(&id)
                .and_then(|old| old["updated_at"].as_f64())
                .is_none_or(|old| modified > old)
            {
                output.insert(id, row);
            }
        }
    }
    let mut rows: Vec<_> = output.into_values().collect();
    rows.sort_by(|a, b| {
        b["updated_at"]
            .as_f64()
            .unwrap_or(0.0)
            .total_cmp(&a["updated_at"].as_f64().unwrap_or(0.0))
    });
    if !chat_directory {
        rows.truncate(MAX_SESSIONS);
    }
    let mut matched = BTreeSet::new();
    for row in &mut rows {
        let id = row["id"].as_str().unwrap_or("");
        let suffix = format!("-{id}");
        if let Some((name, _)) = running.iter().find(|(name, _)| name.ends_with(&suffix)) {
            matched.insert(name.clone());
            row["session"] = json!(name);
            if row["_working"] == true {
                row["state"] = json!("running");
            } else {
                row["state"] = json!("idle");
            }
        }
    }
    let mut cwd_rows = BTreeMap::<String, usize>::new();
    let mut cwd_sessions = BTreeMap::<String, Vec<String>>::new();
    for row in &rows {
        if row["session"].is_null() {
            *cwd_rows
                .entry(row["cwd"].as_str().unwrap_or("").into())
                .or_default() += 1;
        }
    }
    for (name, cwd) in running {
        if !matched.contains(name) {
            cwd_sessions
                .entry(cwd.clone())
                .or_default()
                .push(name.clone());
        }
    }
    for row in &mut rows {
        if !row["session"].is_null() {
            continue;
        }
        let cwd = row["cwd"].as_str().unwrap_or("");
        if cwd_rows.get(cwd) == Some(&1)
            && cwd_sessions.get(cwd).is_some_and(|names| names.len() == 1)
        {
            let name = &cwd_sessions[cwd][0];
            matched.insert(name.clone());
            row["session"] = json!(name);
            if row["_working"] == true {
                row["state"] = json!("running");
            } else {
                row["state"] = json!("idle");
            }
        }
    }
    for row in &mut rows {
        if let Some(object) = row.as_object_mut() {
            object.remove("_working");
        }
    }
    Ok(rows)
}

fn prepare_environment(
    mut inherited: std::collections::HashMap<std::ffi::OsString, std::ffi::OsString>,
    config: &Path,
) -> std::collections::HashMap<std::ffi::OsString, std::ffi::OsString> {
    inherited.remove(std::ffi::OsStr::new("NACRE_AI_CLAUDE_TMUX_CHILD"));
    // Under Wayland, avoid stale Xwayland clipboard data from Claude's xclip-first paste.
    if inherited
        .get(std::ffi::OsStr::new("WAYLAND_DISPLAY"))
        .is_some_and(|display| !display.is_empty())
    {
        inherited.remove(std::ffi::OsStr::new("DISPLAY"));
    }
    inherited.insert("CLAUDE_CONFIG_DIR".into(), config.as_os_str().into());
    inherited
}
fn merged_status_line(settings: &[Value]) -> serde_json::Map<String, Value> {
    let mut merged = serde_json::Map::new();
    for data in settings {
        if let Some(line) = data.get("statusLine").and_then(Value::as_object) {
            merged.extend(line.clone());
        }
    }
    merged
}
struct LaunchOptions<'a> {
    full_access: bool,
    status_line: &'a serde_json::Map<String, Value>,
    account: &'a str,
    resume: Option<&'a str>,
    session_name: Option<&'a str>,
    title_hook: Option<&'a Path>,
    session_id: Option<&'a str>,
    vault: &'a Path,
    usage_binary: &'a Path,
}

/// Claude's hooks for a Nacre chat: its title, and what it is doing, for the window title (`claude_tmux_options`).
/// Claude sends `Notification` only while the user is away from the chat, so only then does the desktop notify too.
fn chat_hooks(title: &Path) -> Value {
    let run = |command: String| json!({"type":"command","command":command});
    let state = |state: &str| {
        run(format!(
            "[ -z \"$TMUX_PANE\" ] || tmux set-option -p -t \"$TMUX_PANE\" {} {state} 2>/dev/null || :",
            ai_core::CHAT_STATE
        ))
    };
    let notify = run(
        "[ -z \"$TMUX_PANE\" ] || notify-send -a 'Nacre AI' 'Claude needs you' \
         \"$(tmux display-message -p -t \"$TMUX_PANE\" '#{s/^[^0-9A-Za-z]+ +//:pane_title}')\" 2>/dev/null || :"
            .into(),
    );
    json!({
        "UserPromptSubmit":[{"hooks":[run(shell_quote(&title.to_string_lossy())), state("working")]}],
        "PreToolUse":[{"matcher":"AskUserQuestion|ExitPlanMode","hooks":[state("waiting")]}],
        "PermissionRequest":[{"hooks":[state("waiting")]}],
        "PostToolUse":[{"hooks":[state("working")]}],
        "PostToolUseFailure":[{"hooks":[state("working")]}],
        "Notification":[{"matcher":"permission_prompt|elicitation_dialog","hooks":[state("waiting"), notify]}],
        "Stop":[{"hooks":[state("done")]}],
    })
}

fn launch_args(options: LaunchOptions<'_>) -> Vec<String> {
    let LaunchOptions {
        full_access,
        status_line,
        account,
        resume,
        session_name,
        title_hook,
        session_id,
        vault,
        usage_binary,
    } = options;
    let mut args = Vec::new();
    if full_access {
        args.push("--dangerously-skip-permissions".into());
    }
    args.extend([
        "--append-system-prompt".into(),
        guidance(),
        "--add-dir".into(),
        vault.to_string_lossy().into_owned(),
    ]);
    let mut usage = vec![
        usage_binary.to_string_lossy().into_owned(),
        "capture".into(),
        "--agent".into(),
        "claude".into(),
        "--account".into(),
        account.into(),
    ];
    if let Some(command) = status_line.get("command").and_then(Value::as_str) {
        usage.extend(["--delegate".into(), command.into()]);
    }
    let mut status = status_line.clone();
    status.insert("type".into(), json!("command"));
    status.insert(
        "command".into(),
        json!(usage
            .iter()
            .map(|item| shell_quote(item))
            .collect::<Vec<_>>()
            .join(" ")),
    );
    let mut overlay = serde_json::Map::new();
    overlay.insert("statusLine".into(), Value::Object(status));
    if let Some(hook) = title_hook {
        overlay.insert("hooks".into(), chat_hooks(hook));
    }
    args.extend(["--settings".into(), Value::Object(overlay).to_string()]);
    if let Some(name) = session_name.filter(|name| !name.trim().is_empty()) {
        args.extend(["--name".into(), name.into()]);
    }
    if let Some(id) = session_id {
        args.extend(["--session-id".into(), id.into()]);
    }
    if let Some(id) = resume {
        args.extend(["--resume".into(), id.into()]);
    }
    args
}
/// Record `folders` as trusted in this account's Claude state, as answering yes in Claude does.
/// Trust covers the folders below, so every new chat under Nacre's chat folder is included.
fn trust_folders(config: &Path, folders: &[&Path]) -> Result<()> {
    use std::io::Write;
    let file = config.join(".claude.json");
    // Follow a linked state file instead of replacing the link.
    let file = fs::canonicalize(&file).unwrap_or(file);
    let mut state: Value = match fs::read(&file) {
        Ok(bytes) => serde_json::from_slice(&bytes)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => json!({}),
        Err(error) => return Err(error.into()),
    };
    let projects = state
        .as_object_mut()
        .ok_or_else(|| err("Claude state is not an object"))?
        .entry("projects")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| err("Claude projects are not an object"))?;
    let mut changed = false;
    for folder in folders {
        let project = projects
            .entry(folder.to_string_lossy())
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .ok_or_else(|| err("Claude project is not an object"))?;
        changed |=
            project.insert("hasTrustDialogAccepted".into(), json!(true)) != Some(json!(true));
    }
    if changed {
        let parent = file
            .parent()
            .ok_or_else(|| err("Claude state has no folder"))?;
        // A new temporary file is private (0600), as Claude's own state is.
        let mut next = tempfile::NamedTempFile::new_in(parent)?;
        serde_json::to_writer_pretty(&mut next, &state)?;
        next.flush()?;
        next.persist(&file)?;
    }
    Ok(())
}
fn tmux_child(
    exe: &str,
    command: &str,
    project: &str,
    path: &str,
    account: &str,
    thread: Option<&str>,
    chat: bool,
) -> String {
    let mut child = format!(
        "NACRE_AI_CLAUDE_TMUX_CHILD=1 {} nacre-ai-claude {} --project {} --path {} --account {}",
        shell_quote(exe),
        command,
        shell_quote(project),
        shell_quote(path),
        shell_quote(account)
    );
    if let Some(id) = thread {
        child.push_str(&format!(" --thread-id {}", shell_quote(id)));
    }
    if chat {
        child.push_str(" --chat-directory");
    }
    ai_core::hold_failed_tmux_command(&child)
}
fn worktree_args(root: &Path, destination: &Path, task: &str, has_head: bool) -> Vec<String> {
    let mut args = vec![
        "-C".into(),
        root.to_string_lossy().into_owned(),
        "worktree".into(),
        "add".into(),
    ];
    if !has_head {
        args.push("--orphan".into());
    }
    args.extend([
        "-b".into(),
        format!("claude/{task}"),
        destination.to_string_lossy().into_owned(),
    ]);
    args
}
fn background_agent_id(agents: &[Value], roster: &Value, thread: &str) -> Option<String> {
    agents
        .iter()
        .find(|agent| {
            agent.get("kind").and_then(Value::as_str) == Some("background")
                && agent.get("id").and_then(Value::as_str).is_some()
                && agent.get("sessionId").and_then(Value::as_str) == Some(thread)
        })
        .and_then(|agent| agent.get("id"))
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| {
            agents.iter().find_map(|agent| {
                if agent.get("kind").and_then(Value::as_str) != Some("background") {
                    return None;
                }
                let id = agent.get("id")?.as_str()?;
                let launch_path = roster
                    .pointer(&format!("/workers/{id}/dispatch/launch/sessionId"))?
                    .as_str()?;
                (Path::new(launch_path)
                    .file_stem()
                    .and_then(|name| name.to_str())
                    == Some(thread))
                .then(|| id.to_owned())
            })
        })
}
fn background_session(
    binary: &Path,
    config: &Path,
    thread: &str,
    envs: &std::collections::HashMap<std::ffi::OsString, std::ffi::OsString>,
) -> Option<String> {
    let mut command = Command::new(binary);
    command.args(["agents", "--json"]).envs(envs);
    let output = bounded_output(command, Duration::from_secs(10))?;
    let agents: Vec<Value> = serde_json::from_slice(&output.stdout).ok()?;
    if let Some(exact) = background_agent_id(&agents, &json!({}), thread) {
        return Some(exact);
    }
    let roster = read_file_limited(&config.join("daemon/roster.json"), MAX_ROSTER).ok()??;
    let roster: Value = serde_json::from_slice(&roster).ok()?;
    background_agent_id(&agents, &roster, thread)
}

fn run_inner(args: &[String]) -> Result<i32> {
    let mut command = String::new();
    let mut project = "general-chat".to_owned();
    let mut path = home()?.join(".local/share/nacre/ai/chats");
    let mut account = String::new();
    let mut thread = None;
    let mut chat_directory = false;
    let mut tmux = false;
    let mut i = 0;
    while i < args.len() {
        let value = |offset: usize, label: &str| {
            args.get(offset)
                .ok_or_else(|| err(format!("{label} requires a value")))
        };
        match args[i].as_str() {
            "new" | "resume" | "list" | "login" => {
                if !command.is_empty() {
                    return Err(err("Exactly one Claude command is required"));
                }
                command = args[i].clone();
            }
            "--project" => {
                i += 1;
                project = value(i, "--project")?.clone();
            }
            "--path" => {
                i += 1;
                path = PathBuf::from(value(i, "--path")?);
            }
            "--account" => {
                i += 1;
                account = value(i, "--account")?.clone();
            }
            "--thread-id" => {
                i += 1;
                thread = Some(value(i, "--thread-id")?.clone());
            }
            "--chat-directory" => chat_directory = true,
            "--tmux" => tmux = true,
            "-h" | "--help" => {
                print!("{}", help());
                return Ok(0);
            }
            other => return Err(err(format!("Unknown Claude option: {other}"))),
        }
        i += 1;
    }
    if command.is_empty() {
        return Err(err("A Claude command is required"));
    }
    if !path.is_absolute()
        || !project
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        || !project
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err(err("A valid project ID and absolute path are required"));
    }
    let config = ai_core::account_home("claude", Some(&account))?;
    let is_tmux_child =
        env::var_os("NACRE_AI_CLAUDE_TMUX_CHILD").as_deref() == Some(std::ffi::OsStr::new("1"));
    env::remove_var("NACRE_AI_CLAUDE_TMUX_CHILD");
    let envs = prepare_environment(env::vars_os().collect(), &config);
    let skills = Command::new(home()?.join(".local/bin/nacre-ai-skills"))
        .args(["--claude-home", &config.to_string_lossy()])
        .envs(&envs)
        .status()?;
    if !skills.success() {
        return Err(err("Could not prepare Claude skills"));
    }
    if command == "list" {
        let running = running_sessions(&project, &account);
        let chats = history(&config, &path, chat_directory, &running).unwrap_or_default();
        println!("{}", serde_json::to_string(&chats)?);
        return Ok(0);
    }
    let binary =
        executable("claude").ok_or_else(|| err("Claude Code is not installed on this host"))?;
    if command == "login" {
        let error = Command::new(binary)
            .args(["auth", "login"])
            .envs(&envs)
            .exec();
        return Err(error.into());
    }
    let new_id = if command == "new" {
        thread
            .clone()
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string())
    } else {
        thread.clone().unwrap_or_default()
    };
    if command == "new" && !valid_id(&new_id) {
        return Err(err("A valid Claude session ID is required"));
    }
    if command == "resume" && executable("tmux").is_some() {
        let id = thread
            .as_deref()
            .filter(|id| valid_id(id))
            .ok_or_else(|| err("A valid Claude session ID is required"))?;
        if let Some(session) =
            matching_running_session(&project, &account, id, &path, &config, chat_directory)?
        {
            let already_in_target =
                is_tmux_child && current_tmux_session().as_deref() == Some(session.as_str());
            if !already_in_target {
                let mut args = vec![
                    "attach-session".to_owned(),
                    "-t".to_owned(),
                    format!("={session}"),
                ];
                args.extend(ai_core::claude_tmux_options(&session, "Load chat"));
                let error = Command::new("tmux").args(args).envs(&envs).exec();
                return Err(error.into());
            }
        }
    }
    if tmux {
        let tag = account_tag(&account);
        let suffix = new_id.clone();
        let name = format!("ai-{project}-claude-{tag}-{suffix}");
        let exe = crate::process::current_exe()?;
        let child = tmux_child(
            &exe.to_string_lossy(),
            &command,
            &project,
            &path.to_string_lossy(),
            &account,
            Some(&suffix),
            chat_directory,
        );
        let mut args = ["new-session", "-A", "-s", &name, &child]
            .map(String::from)
            .to_vec();
        let fallback = if command == "new" {
            "New chat"
        } else {
            "Load chat"
        };
        args.extend(ai_core::claude_tmux_options(&name, fallback));
        let error = Command::new("tmux").args(args).envs(&envs).exec();
        return Err(error.into());
    }
    let directory = if command == "resume" {
        path.clone()
    } else {
        prepare_directory(&path, &project, chat_directory)?
    };
    if !directory.is_dir() {
        return Err(err("The saved workspace no longer exists"));
    }
    env::set_current_dir(&directory)?;
    let vault = env::var_os("NACRE_BRAIN")
        .map(PathBuf::from)
        .unwrap_or(home()?.join("Documents/Nacre-Brain"));
    fs::create_dir_all(&vault)?;
    // Nacre's own chat folders and the Brain open without Claude's folder question; projects still ask.
    let mut trusted = vec![vault.as_path()];
    if chat_directory && command == "new" {
        trusted.push(&path);
    }
    if let Err(error) = trust_folders(&config, &trusted) {
        eprintln!("Claude may ask about this folder: {error}");
    }
    let settings = [
        config.join("settings.json"),
        directory.join(".claude/settings.json"),
        directory.join(".claude/settings.local.json"),
    ];
    let setting_values = settings
        .iter()
        .filter_map(|file| read_file(file).ok().flatten())
        .filter_map(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .collect::<Vec<_>>();
    let status = merged_status_line(&setting_values);
    if command == "resume" {
        let id = thread
            .as_deref()
            .filter(|id| valid_id(id))
            .ok_or_else(|| err("A valid Claude session ID is required"))?;
        if let Some(agent) = background_session(&binary, &config, id, &envs) {
            let error = Command::new(binary)
                .args(["attach", &agent])
                .envs(&envs)
                .exec();
            return Err(error.into());
        }
        let usage = home()?.join(".local/bin/nacre-ai-usage");
        let transcript = project_directory(&config, &directory).join(format!("{id}.jsonl"));
        let records = jsonl(&transcript);
        let custom_title = records.iter().any(|record| {
            record.get("type").and_then(Value::as_str) == Some("custom-title")
                && record
                    .get("customTitle")
                    .and_then(Value::as_str)
                    .is_some_and(|title| !title.trim().is_empty())
        });
        let name = (!custom_title).then(|| title_from(&records)).flatten();
        let hook = home()?.join(".local/bin/nacre-ai-claude-title-hook");
        let argv = launch_args(LaunchOptions {
            full_access: ai_core::full_access(),
            status_line: &status,
            account: &account,
            resume: Some(id),
            session_name: name.as_deref(),
            title_hook: Some(&hook),
            session_id: None,
            vault: &vault,
            usage_binary: &usage,
        });
        let error = Command::new(binary).args(argv).envs(&envs).exec();
        return Err(error.into());
    }
    let usage = home()?.join(".local/bin/nacre-ai-usage");
    let hook = home()?.join(".local/bin/nacre-ai-claude-title-hook");
    let argv = launch_args(LaunchOptions {
        full_access: ai_core::full_access(),
        status_line: &status,
        account: &account,
        resume: None,
        session_name: None,
        title_hook: Some(&hook),
        session_id: Some(&new_id),
        vault: &vault,
        usage_binary: &usage,
    });
    let error = Command::new(binary).args(argv).envs(&envs).exec();
    Err(error.into())
}

fn prepare_directory(root: &Path, project: &str, chat: bool) -> Result<PathBuf> {
    if chat {
        let directory = root.join(uuid::Uuid::new_v4().simple().to_string());
        fs::create_dir_all(&directory)?;
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&directory, fs::Permissions::from_mode(0o700))?;
        return Ok(directory);
    }
    let task = uuid::Uuid::new_v4().simple().to_string();
    let directory = home()?
        .join(".local/share/nacre/ai/worktrees")
        .join(project)
        .join(&task);
    fs::create_dir_all(directory.parent().ok_or("Invalid Claude worktree path")?)?;
    let has_head = Command::new("git")
        .args([
            "-C",
            &root.to_string_lossy(),
            "rev-parse",
            "--verify",
            "HEAD",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?
        .success();
    if !Command::new("git")
        .args(worktree_args(root, &directory, &task, has_head))
        .status()?
        .success()
    {
        return Err(err("Could not create Claude worktree"));
    }
    Ok(directory)
}
fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}
fn help() -> &'static str {
    HELP
}
fn guidance() -> String {
    "This session was opened with Nacre AI. If they exist, read ~/.codex/AGENTS.md for shared personal workflow and ~/.config/nacre/ai/projects.json for project/build-host locations. Read the selected project and working directory AGENTS.md as well as CLAUDE.md before editing. Follow project instructions and use isolated worktrees. Keep this conversation when the user changes project. Search the private brain with nacre-brain search and automatically save durable findings using nacre-brain note; the nacre-brain skill has the details. Codex-specific title tools do not apply to Claude: use Claude native session titles and /rename. Never copy Codex or Claude credentials between accounts. A General chat folder is for conversation; resolve relevant projects later using nacre-ai-context QUERY. Save meaningful findings through nacre-ai-memory with --world and --topic, including personal and research topics. Do not store transcripts or turn suggestions into facts.".into()
}

pub fn run(args: &[String]) -> Result<i32> {
    ai_core::prepare_provider_launch();
    match run_inner(args) {
        Ok(code) => Ok(code),
        Err(error) => {
            eprintln!("nacre-ai-claude: {error}");
            Ok(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    use tempfile::tempdir;

    const CURRENT_ID: &str = "7b7db928-7582-4a1e-91b2-e6b601ca8a2d";
    const PREVIOUS_ID: &str = "9563ba8c-801e-494d-9446-ed9417ebd6e5";
    fn fixture(which: &str) -> (&'static str, &'static str) {
        if which == "current" {
            (
                include_str!("../tests/fixtures/claude/current/sessions-index.json"),
                include_str!("../tests/fixtures/claude/current/session.jsonl"),
            )
        } else {
            (
                include_str!("../tests/fixtures/claude/previous/sessions-index.json"),
                include_str!("../tests/fixtures/claude/previous/session.jsonl"),
            )
        }
    }
    fn put_fixture(config: &Path, cwd: &Path, which: &str, id: &str) -> PathBuf {
        let project = config
            .join("projects")
            .join(sanitized(&cwd.to_string_lossy()));
        fs::create_dir_all(&project).unwrap();
        let (index, transcript) = fixture(which);
        fs::write(project.join("sessions-index.json"), index).unwrap();
        let transcript = transcript.replace("/fixture", &cwd.to_string_lossy());
        fs::write(project.join(format!("{id}.jsonl")), transcript).unwrap();
        project
    }

    #[test]
    fn general_chat_lists_chats_started_by_hand_in_the_home_folder() {
        let temp = tempfile::tempdir().unwrap();
        let own_home = fs::canonicalize(temp.path()).unwrap();
        let config = own_home.join(".claude");
        let root = own_home.join(".local/share/nacre/ai/chats");
        fs::create_dir_all(&root).unwrap();
        let project = put_fixture(&config, &own_home, "current", CURRENT_ID);
        let listed = |root: &Path| {
            history(&config, root, true, &BTreeMap::new())
                .unwrap()
                .into_iter()
                .find(|row| row["id"] == CURRENT_ID)
        };
        // Reopening uses the row's folder, so it must be the home folder.
        let row = listed(&root).expect("home chat");
        assert_eq!(row["cwd"], json!(own_home.to_string_lossy()));
        assert!(listed(&own_home.join("elsewhere")).is_none());
        // A scripted run in the same folder is not a chat.
        let transcript = project.join(format!("{CURRENT_ID}.jsonl"));
        let text = fs::read_to_string(&transcript).unwrap();
        fs::write(
            &transcript,
            format!("{{\"type\":\"mode\",\"entrypoint\":\"sdk-cli\"}}\n{text}"),
        )
        .unwrap();
        assert!(listed(&root).is_none());
    }

    #[test]
    fn trusting_folders_keeps_the_rest_of_the_claude_state() {
        let home = tempfile::tempdir().unwrap();
        let file = home.path().join(".claude.json");
        let folders = [Path::new("/chats"), Path::new("/brain")];
        trust_folders(home.path(), &folders).unwrap();
        fs::write(
            &file,
            r#"{"theme":"dark","projects":{"/work":{"hasTrustDialogAccepted":false},"/chats":{"cost":1}}}"#,
        )
        .unwrap();
        trust_folders(home.path(), &folders).unwrap();
        let state: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        assert_eq!(
            state,
            json!({"theme":"dark","projects":{
                "/work":{"hasTrustDialogAccepted":false},
                "/chats":{"cost":1,"hasTrustDialogAccepted":true},
                "/brain":{"hasTrustDialogAccepted":true}}})
        );
        fs::write(&file, "not json").unwrap();
        assert!(trust_folders(home.path(), &folders).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "not json");
    }

    #[test]
    fn chats_above_the_whole_file_limit_stay_listed_and_loadable() {
        let temp = tempdir().unwrap();
        let config = temp.path().join("claude");
        let chat = temp.path().join("chat");
        fs::create_dir_all(&chat).unwrap();
        let project = put_fixture(&config, &chat, "current", CURRENT_ID);
        let transcript = project.join(format!("{CURRENT_ID}.jsonl"));
        let text = fs::read_to_string(&transcript).unwrap();
        // Sparse padding pushes the transcript past MAX_FILE without disk cost.
        fs::OpenOptions::new()
            .append(true)
            .open(&transcript)
            .unwrap()
            .set_len(MAX_FILE + TAIL_WINDOW + 1024)
            .unwrap();
        fs::OpenOptions::new()
            .append(true)
            .open(&transcript)
            .unwrap()
            .write_all(format!("\n{text}").as_bytes())
            .unwrap();
        let rows = history(&config, &chat, true, &BTreeMap::new()).unwrap();
        assert!(rows.iter().any(|row| row["id"] == CURRENT_ID), "{rows:?}");
        assert!(!messages(&config, CURRENT_ID, &chat).unwrap().is_empty());
    }

    #[test]
    fn list_reads_only_head_and_tail_windows_of_a_large_chat() {
        let temp = tempdir().unwrap();
        let config = temp.path().join("claude");
        let chat = temp.path().join("chat");
        fs::create_dir_all(&chat).unwrap();
        let project = put_fixture(&config, &chat, "current", CURRENT_ID);
        let transcript = project.join(format!("{CURRENT_ID}.jsonl"));
        let mut file = fs::OpenOptions::new()
            .append(true)
            .open(&transcript)
            .unwrap();
        // A record between two window-sized gaps is never read (a whole read would
        // reject the transcript for this schema marker), while the tail title is.
        let padding = format!("{}\n", json!({"type":"progress","pad":"x".repeat(1000)}));
        let gap = (LIST_HEAD_WINDOW.max(LIST_TAIL_WINDOW) / 1000 + 500) as usize;
        for _ in 0..gap {
            file.write_all(padding.as_bytes()).unwrap();
        }
        writeln!(file, r#"{{"schemaVersion":2}}"#).unwrap();
        for _ in 0..gap {
            file.write_all(padding.as_bytes()).unwrap();
        }
        writeln!(
            file,
            r#"{{"type":"custom-title","customTitle":"Tail title"}}"#
        )
        .unwrap();
        drop(file);
        let rows = history(&config, &chat, true, &BTreeMap::new()).unwrap();
        assert_eq!(rows[0]["title"], "Tail title", "{rows:?}");
    }

    #[test]
    fn sessions_that_later_change_folder_stay_listed_and_nested_chat_folders_are_scanned() {
        let temp = tempdir().unwrap();
        let config = temp.path().join("claude");
        let root = temp.path().join("chats");
        // A chat started from inside another chat folder: <root>/<hex>/<hex>.
        let chat = root.join("0".repeat(32)).join("a".repeat(32));
        fs::create_dir_all(&chat).unwrap();
        let project = put_fixture(&config, &chat, "current", CURRENT_ID);
        let transcript = project.join(format!("{CURRENT_ID}.jsonl"));
        // A later record ran in an extra working folder (e.g. the Brain vault).
        let mut later: Value = serde_json::from_str(
            fs::read_to_string(&transcript)
                .unwrap()
                .lines()
                .last()
                .unwrap(),
        )
        .unwrap();
        later["cwd"] = json!(temp.path().join("Nacre-Brain").to_string_lossy());
        fs::OpenOptions::new()
            .append(true)
            .open(&transcript)
            .unwrap()
            .write_all(format!("{later}\n").as_bytes())
            .unwrap();
        let rows = history(&config, &root, true, &BTreeMap::new()).unwrap();
        assert!(rows.iter().any(|row| row["id"] == CURRENT_ID), "{rows:?}");
        assert!(!messages(&config, CURRENT_ID, &chat).unwrap().is_empty());
        // A session that STARTED elsewhere still does not belong to this folder.
        let other = temp.path().join("elsewhere");
        let foreign = put_fixture(&config, &other, "current", CURRENT_ID);
        fs::copy(
            foreign.join(format!("{CURRENT_ID}.jsonl")),
            project.join(format!("{CURRENT_ID}.jsonl")),
        )
        .unwrap();
        assert!(!history(&config, &root, true, &BTreeMap::new())
            .unwrap()
            .iter()
            .any(|row| row["id"] == CURRENT_ID));
        assert!(messages(&config, CURRENT_ID, &chat).is_err());
    }

    #[test]
    fn frozen_help_matches_the_sdk_wording_byte_for_byte() {
        let frozen: Value =
            serde_json::from_str(include_str!("../tests/fixtures/claude-help.json")).unwrap();
        assert_eq!(help(), frozen["stdout"].as_str().unwrap());
    }

    #[test]
    fn current_and_previous_fixtures_run_through_native_reader() {
        let temp = tempdir().unwrap();
        let config = temp.path().join("claude");
        let current_cwd = temp.path().join("current repo");
        let old_cwd = temp.path().join("old-repo");
        let current = put_fixture(&config, &current_cwd, "current", CURRENT_ID);
        let old = put_fixture(&config, &old_cwd, "previous", PREVIOUS_ID);
        let current_rows = messages(&config, CURRENT_ID, &current_cwd).unwrap();
        let old_rows = messages(&config, PREVIOUS_ID, &old_cwd).unwrap();
        assert_eq!(current_rows[0]["text"], "Fixture current prompt");
        assert_eq!(current_rows[1]["text"], "Fixture answer");
        assert_eq!(old_rows[0]["text"], "Fixture previous prompt");
        assert_eq!(old_rows[1]["text"], "Fixture previous answer");
        assert!(session_ids(&current)
            .unwrap()
            .contains(&CURRENT_ID.to_owned()));
        assert!(session_ids(&old).unwrap().contains(&PREVIOUS_ID.to_owned()));
    }

    #[test]
    fn stale_index_raw_files_title_precedence_fallback_cwd_time_and_dedup() {
        let temp = tempdir().unwrap();
        let config = temp.path().join("claude");
        let root = temp.path().join("chat-root");
        let project = put_fixture(&config, &root, "current", CURRENT_ID);
        let raw_id = "12345678-1234-4234-8234-123456789abc";
        let current = fixture("current")
            .1
            .replace("/fixture", &root.to_string_lossy());
        fs::write(project.join(format!("{raw_id}.jsonl")), &current).unwrap();
        // A nested private chat folder may contain a duplicate transcript.
        let child = root.join("0123456789abcdef0123456789abcdef");
        let child_project = config
            .join("projects")
            .join(sanitized(&child.to_string_lossy()));
        fs::create_dir_all(&child_project).unwrap();
        let child_current = current.replace(root.to_str().unwrap(), child.to_str().unwrap());
        fs::write(
            child_project.join(format!("{CURRENT_ID}.jsonl")),
            child_current,
        )
        .unwrap();
        fs::File::options()
            .write(true)
            .open(project.join(format!("{CURRENT_ID}.jsonl")))
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + Duration::from_millis(1_800_000_000_123))
            .unwrap();
        let running = running_sessions_for(
            "chat",
            "work",
            &format!("ai-chat-claude-profile-work-{CURRENT_ID}\t{}\nai-chat-claude-profile-work-b\t{}\nai-chat-claude-default-c\t/fixture\n", root.display(), child.display()),
        );
        let rows = history(&config, &root, true, &running).unwrap();
        assert_eq!(rows.iter().filter(|row| row["id"] == CURRENT_ID).count(), 1);
        let row = rows.iter().find(|row| row["id"] == CURRENT_ID).unwrap();
        assert_eq!(row["title"], "Fixture current title");
        assert!(row["cwd"]
            .as_str()
            .unwrap()
            .starts_with(root.to_str().unwrap()));
        assert_eq!(row["state"], "idle");
        assert_eq!(
            row["session"],
            format!("ai-chat-claude-profile-work-{CURRENT_ID}")
        );
        // The last message's time (2026-01-01T00:00:00Z), not the newer file mtime.
        assert_eq!(row["updated_at"].as_f64().unwrap(), 1_767_225_600.0);
        assert!(rows.iter().any(|row| row["id"] == raw_id));
        // Bookkeeping appended on reconnect or exit leaves the time alone; with no
        // timestamped message the file mtime is the fallback.
        let path = project.join(format!("{raw_id}.jsonl"));
        fs::write(
            &path,
            format!(
                "{current}{}\n{}\n",
                r#"{"type":"bridge-session","timestamp":"2026-11-21T23:53:00Z"}"#,
                r#"{"type":"system","subtype":"informational","timestamp":"2026-11-22T00:01:00Z"}"#,
            ),
        )
        .unwrap();
        let rows = history(&config, &root, true, &running).unwrap();
        let row = rows.iter().find(|row| row["id"] == raw_id).unwrap();
        assert_eq!(row["updated_at"].as_f64().unwrap(), 1_767_225_600.0);
        fs::write(
            &path,
            current.replace(r#""timestamp":"2026-01-01T00:00:00Z","#, ""),
        )
        .unwrap();
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + Duration::from_secs(1_700_000_000))
            .unwrap();
        let rows = history(&config, &root, true, &running).unwrap();
        let row = rows.iter().find(|row| row["id"] == raw_id).unwrap();
        assert_eq!(row["updated_at"].as_f64().unwrap(), 1_700_000_000.0);

        let old_cwd = temp.path().join("old cwd fallback");
        let old_cwd_path = old_cwd.clone();
        let old_project = put_fixture(&config, &old_cwd, "previous", PREVIOUS_ID);
        let (_, previous) = fixture("previous");
        fs::write(old_project.join(format!("{PREVIOUS_ID}.jsonl")), previous).unwrap();
        let old = history(&config, &old_cwd, true, &BTreeMap::new()).unwrap();
        let old_cwd = old_cwd.to_string_lossy().into_owned();
        assert_eq!(old[0]["cwd"].as_str(), Some(old_cwd.as_str()));
        assert_eq!(old[0]["title"], "Fixture previous prompt");

        let fallback_session = "ai-chat-claude-profile-work-previous";
        let fallback_running =
            running_sessions_for("chat", "work", &format!("{fallback_session}\t{}", old_cwd));
        let old = history(&config, &old_cwd_path, true, &fallback_running).unwrap();
        assert_eq!(old[0]["session"], fallback_session);
        assert_eq!(old[0]["state"], "idle");
    }

    #[test]
    fn transcript_busy_state_tracks_prompts_tools_turn_ends_progress_and_staleness() {
        let recent = Some(std::time::SystemTime::now());
        let records = |jsonl: &str| {
            jsonl
                .lines()
                .map(|line| serde_json::from_str::<Value>(line).unwrap())
                .collect::<Vec<_>>()
        };
        assert!(transcript_working(
            &records(r#"{"type":"user","message":{"content":"prompt"}}"#),
            recent
        ));
        assert!(transcript_working(
            &records(
                r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"tool-1"}],"stop_reason":"tool_use"}}"#
            ),
            recent
        ));
        assert!(transcript_working(
            &records(
                r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"tool-1"}],"stop_reason":"tool_use"}}
{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"tool-1","content":"done"}]}}"#
            ),
            recent
        ));
        assert!(!transcript_working(
            &records(
                r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"tool-1"}],"stop_reason":"tool_use"}}
{"type":"assistant","message":{"content":[{"type":"text","text":"answer"}],"stop_reason":"end_turn"}}"#
            ),
            recent
        ));
        assert!(transcript_working(
            &records(
                r#"{"type":"assistant","message":{"content":[{"type":"text","text":"thinking"}],"stop_reason":null}}
{"type":"progress","data":{"type":"hook_progress"}}"#
            ),
            recent
        ));
        assert!(transcript_working(
            &records(
                r#"{"type":"user","message":{"content":"prompt"}}
{"type":"assistant","message":{"content":[{"type":"text","text":"partial"}],"stop_reason":null}}"#
            ),
            recent
        ));
        assert!(transcript_working(
            &records(
                r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"tool-1"}],"stop_reason":"tool_use"}}
{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"tool-1","content":"done"}]}}
{"type":"assistant","message":{"content":[{"type":"text","text":"partial final"}],"stop_reason":null}}"#
            ),
            recent
        ));
        assert!(!transcript_working(
            &records(
                r#"{"type":"user","message":{"content":"prompt"}}
{"type":"assistant","message":{"content":[{"type":"text","text":"answer"}],"stop_reason":"end_turn"}}"#
            ),
            recent
        ));
        let now = chrono::Utc::now().to_rfc3339();
        assert!(transcript_working(
            &records(&format!(
                r#"{{"type":"assistant","message":{{"content":[{{"type":"text","text":"synthetic answer"}}],"stop_reason":"end_turn"}}}}
{{"type":"ephemeral","timestamp":"{now}"}}"#
            )),
            None
        ));
        assert!(!transcript_working(
            &records(
                r#"{"type":"assistant","message":{"content":[{"type":"text","text":"synthetic answer"}],"stop_reason":"end_turn"}}
{"type":"ephemeral","timestamp":"2026-11-13T01:00:00.000Z"}"#
            ),
            Some(
                std::time::SystemTime::now()
                    - EPHEMERAL_WORKING_STALE_AFTER
                    - Duration::from_secs(1)
            )
        ));
        assert!(!transcript_working(
            &records(
                r#"{"type":"assistant","message":{"content":[{"type":"text","text":"synthetic answer"}],"stop_reason":"end_turn"}}
{"type":"system","subtype":"turn_duration","timestamp":"2026-11-13T01:00:00.000Z"}
{"type":"permission-mode","timestamp":"2026-11-13T01:00:10.000Z"}
{"type":"queue-operation","timestamp":"2026-11-13T01:00:11.000Z"}"#
            ),
            recent
        ));
        assert!(transcript_working(
            &records(
                r#"{"type":"user","message":{"content":"prompt"}}
{"type":"assistant","message":{"content":[{"type":"text","text":"answer"}],"stop_reason":"end_turn"}}
{"type":"hook_progress","hookName":"Stop"}"#
            ),
            recent
        ));
        assert!(!transcript_working(
            &records(r#"{"type":"user","message":{"content":"prompt"}}"#),
            Some(std::time::SystemTime::now() - WORKING_STALE_AFTER - Duration::from_secs(1))
        ));
        // A stale unresolved tool call remains active because work is still in flight.
        assert!(transcript_working(
            &records(
                r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"tool-1"}],"stop_reason":"tool_use"}}"#
            ),
            Some(std::time::SystemTime::now() - WORKING_STALE_AFTER - Duration::from_secs(1))
        ));
    }

    #[test]
    fn working_state_follows_record_timestamps_not_metadata_writes() {
        let records = |jsonl: &str| {
            jsonl
                .lines()
                .map(|line| serde_json::from_str::<Value>(line).unwrap())
                .collect::<Vec<_>>()
        };
        let at = |age: Duration| {
            (chrono::Utc::now() - chrono::Duration::from_std(age).unwrap()).to_rfc3339()
        };
        let (now, old) = (
            at(Duration::ZERO),
            at(WORKING_STALE_AFTER + Duration::from_secs(60)),
        );
        let metadata = format!(
            r#"{{"type":"custom-title","customTitle":"t"}}
{{"type":"ai-title","aiTitle":"t"}}
{{"type":"mode","mode":"normal"}}
{{"type":"bridge-session","timestamp":"{now}"}}
{{"type":"system","subtype":"informational","timestamp":"{now}"}}"#
        );
        let fresh_file = Some(std::time::SystemTime::now());
        // 1: a compaction summary is not a pending prompt, whatever is written after it.
        assert!(!transcript_working(
            &records(&format!(
                r#"{{"type":"system","subtype":"compact_boundary","timestamp":"{old}"}}
{{"type":"user","message":{{"content":"summary"}},"isCompactSummary":true,"isVisibleInTranscriptOnly":true,"timestamp":"{now}"}}
{metadata}"#
            )),
            fresh_file
        ));
        // 2: a genuine pending prompt stamped now is working.
        assert!(transcript_working(
            &records(&format!(
                r#"{{"type":"user","message":{{"content":"prompt"}},"timestamp":"{now}"}}"#
            )),
            fresh_file
        ));
        // 3: an old pending prompt stays stale despite a fresh file and fresh metadata.
        assert!(!transcript_working(
            &records(&format!(
                r#"{{"type":"user","message":{{"content":"prompt"}},"timestamp":"{old}"}}
{metadata}"#
            )),
            fresh_file
        ));
        // 4: a tool in flight is working whatever the age.
        assert!(transcript_working(
            &records(&format!(
                r#"{{"type":"assistant","message":{{"content":[{{"type":"tool_use","id":"tool-1"}}],"stop_reason":"tool_use"}},"timestamp":"{old}"}}"#
            )),
            fresh_file
        ));
        // An interrupted turn is idle, even with a tool in flight and a fresh timestamp.
        assert!(!transcript_working(
            &records(&format!(
                r#"{{"type":"assistant","message":{{"content":[{{"type":"tool_use","id":"tool-1"}}],"stop_reason":"tool_use"}},"timestamp":"{now}"}}
{{"type":"user","message":{{"content":[{{"type":"tool_result","tool_use_id":"tool-1","content":"x"}},{{"type":"text","text":"[Request interrupted by user for tool use]"}}]}},"timestamp":"{now}"}}
{metadata}"#
            )),
            fresh_file
        ));
    }

    #[test]
    fn unsupported_index_and_jsonl_schema_and_unsafe_ancestor_fail_closed() {
        let temp = tempdir().unwrap();
        let config = temp.path().join("claude");
        let cwd = temp.path().join("repo");
        let project = put_fixture(&config, &cwd, "current", CURRENT_ID);
        fs::write(
            project.join("sessions-index.json"),
            r#"{"version":2,"entries":[]}"#,
        )
        .unwrap();
        assert!(session_ids(&project)
            .unwrap_err()
            .to_string()
            .contains("Unsupported"));
        fs::write(project.join("sessions-index.json"), "{bad json").unwrap();
        assert!(session_ids(&project)
            .unwrap()
            .contains(&CURRENT_ID.to_owned()));
        fs::write(
            project.join(format!("{CURRENT_ID}.jsonl")),
            format!("{{\"schemaVersion\":99}}\n{}", fixture("current").1),
        )
        .unwrap();
        assert!(messages(&config, CURRENT_ID, &cwd).unwrap().is_empty());
        fs::write(
            project.join(format!("{CURRENT_ID}.jsonl")),
            fixture("current").1,
        )
        .unwrap();
        let linked = temp.path().join("linked-config");
        std::os::unix::fs::symlink(&config, &linked).unwrap();
        assert!(messages(&linked, CURRENT_ID, &cwd).is_err());
    }

    #[test]
    fn sidechain_meta_and_invalid_rows_do_not_become_messages() {
        let base = json!({"type":"user","uuid":"11111111-1111-4111-8111-111111111111","message":{"content":"real prompt"}});
        assert_eq!(
            message_rows(std::slice::from_ref(&base), CURRENT_ID).len(),
            1
        );
        let sidechain = json!({"type":"user","isSidechain":true,"uuid":"11111111-1111-4111-8111-111111111111","message":{"content":"hidden"}});
        assert!(message_rows(&[sidechain], CURRENT_ID).is_empty());
        let meta = json!({"type":"user","isMeta":true,"uuid":"11111111-1111-4111-8111-111111111111","message":{"content":"hidden"}});
        assert!(message_rows(std::slice::from_ref(&meta), CURRENT_ID).is_empty());
        assert_eq!(message_rows(&[base.clone(), meta], CURRENT_ID).len(), 1);
        let malformed = json!({"type":"assistant","uuid":"bad","message":{"content":"invalid"}});
        assert!(message_rows(&[malformed], CURRENT_ID).is_empty());
    }

    #[test]
    fn explicit_titles_beat_recent_prompts_and_worktrees_parse_as_history_roots() {
        let prompt = json!({"type":"user","uuid":"11111111-1111-4111-8111-111111111111","message":{"content":"first prompt"}});
        let generated = json!({"type":"summary","aiTitle":"AI title","summary":"Stable summary","lastPrompt":"Recent prompt"});
        assert_eq!(
            title_from(&[prompt.clone(), generated.clone()]).as_deref(),
            Some("AI title")
        );
        let mut summary = generated.clone();
        summary.as_object_mut().unwrap().remove("aiTitle");
        assert_eq!(
            title_from(&[prompt.clone(), summary]).as_deref(),
            Some("Recent prompt")
        );
        let mut recent = generated;
        recent.as_object_mut().unwrap().remove("aiTitle");
        recent.as_object_mut().unwrap().remove("summary");
        assert_eq!(
            title_from(&[prompt.clone(), recent]).as_deref(),
            Some("Recent prompt")
        );
        assert_eq!(title_from(&[prompt.clone(), json!({"type":"custom-title","customTitle":"Older title"}), json!({"type":"custom-title","customTitle":"","aiTitle":"","summary":"","lastPrompt":""})]).as_deref(), Some("first prompt"));
        assert_eq!(title_from(&[prompt]).as_deref(), Some("first prompt"));
        assert_eq!(
            parse_worktree_list(
                "worktree /repo\nHEAD abc\n\nworktree /worktree\nbranch refs/heads/task\n"
            ),
            vec![PathBuf::from("/repo"), PathBuf::from("/worktree")]
        );
    }

    #[test]
    fn account_environment_status_overlay_launch_and_resume_contracts_hold() {
        let mut inherited = HashMap::new();
        inherited.insert("CODEX_HOME".into(), "/codex-profile".into());
        inherited.insert("PATH".into(), "/bin".into());
        let envs = prepare_environment(inherited, Path::new("/private/claude-profile"));
        assert_eq!(
            envs.get(std::ffi::OsStr::new("CLAUDE_CONFIG_DIR"))
                .unwrap()
                .to_string_lossy()
                .as_ref(),
            "/private/claude-profile"
        );
        assert_eq!(
            envs.get(std::ffi::OsStr::new("CODEX_HOME"))
                .unwrap()
                .to_string_lossy()
                .as_ref(),
            "/codex-profile"
        );

        let mut wayland = HashMap::new();
        wayland.insert("WAYLAND_DISPLAY".into(), "wayland-1".into());
        wayland.insert("DISPLAY".into(), ":0".into());
        assert!(!prepare_environment(wayland, Path::new("/profile"))
            .contains_key(std::ffi::OsStr::new("DISPLAY")));

        for wayland_display in [None, Some("")] {
            let mut x11 = HashMap::new();
            x11.insert("DISPLAY".into(), ":0".into());
            if let Some(value) = wayland_display {
                x11.insert("WAYLAND_DISPLAY".into(), value.into());
            }
            assert_eq!(
                prepare_environment(x11, Path::new("/profile"))
                    .get(std::ffi::OsStr::new("DISPLAY"))
                    .map(|value| value.to_string_lossy().into_owned()),
                Some(":0".into())
            );
        }

        let status = merged_status_line(&[
            json!({"statusLine":{"command":"custom","padding":1}}),
            json!({"statusLine":{"padding":2,"mode":"compact"}}),
        ]);
        assert_eq!(status["command"], "custom");
        assert_eq!(status["padding"], 2);
        assert_eq!(status["mode"], "compact");
        let vault = Path::new("/private/brain");
        let usage = Path::new("/private/bin/nacre-ai-usage");
        let resume_id = "7b7db928-7582-4a1e-91b2-e6b601ca8a2d";
        let standard = launch_args(LaunchOptions {
            full_access: false,
            status_line: &status,
            account: "work",
            resume: Some(resume_id),
            session_name: Some("Saved chat"),
            title_hook: None,
            session_id: None,
            vault,
            usage_binary: usage,
        });
        assert!(!standard.contains(&"--dangerously-skip-permissions".into()));
        assert!(standard
            .windows(2)
            .any(|pair| pair[0] == "--resume" && pair[1] == resume_id));
        assert!(standard
            .windows(2)
            .any(|pair| pair[0] == "--name" && pair[1] == "Saved chat"));
        let hook = Path::new("/private/bin/nacre-ai-claude-title-hook");
        let elevated = launch_args(LaunchOptions {
            full_access: true,
            status_line: &status,
            account: "",
            resume: None,
            session_name: None,
            title_hook: Some(hook),
            session_id: Some(resume_id),
            vault,
            usage_binary: usage,
        });
        assert!(elevated.contains(&"--dangerously-skip-permissions".into()));
        let settings_index = elevated
            .iter()
            .position(|item| item == "--settings")
            .unwrap();
        let settings: Value = serde_json::from_str(&elevated[settings_index + 1]).unwrap();
        assert_eq!(settings["statusLine"]["padding"], 2);
        assert_eq!(settings["statusLine"]["mode"], "compact");
        assert_eq!(
            settings["hooks"]["UserPromptSubmit"][0]["hooks"][0]["type"],
            "command"
        );
        // Run directly: a packaged hook is a shell wrapper, not a Python file.
        assert_eq!(
            settings["hooks"]["UserPromptSubmit"][0]["hooks"][0]["command"],
            "'/private/bin/nacre-ai-claude-title-hook'"
        );
        for (event, hook, state) in [
            ("UserPromptSubmit", 1, "working"),
            ("PreToolUse", 0, "waiting"),
            ("PermissionRequest", 0, "waiting"),
            ("PostToolUse", 0, "working"),
            ("Notification", 0, "waiting"),
            ("Stop", 0, "done"),
        ] {
            let command = settings["hooks"][event][0]["hooks"][hook]["command"].as_str();
            assert!(
                command.is_some_and(|c| c.contains(&format!("@nacre_state {state} "))),
                "{event}"
            );
        }
        assert!(elevated
            .windows(2)
            .any(|pair| pair[0] == "--session-id" && pair[1] == resume_id));
        assert_eq!(account_tag(""), "default");
        assert_eq!(account_tag("work"), "profile-work");
        assert!(
            running_sessions_for("p", "work", "ai-p-claude-profile-work-1\t/repo")
                .contains_key("ai-p-claude-profile-work-1")
        );
        assert!(running_sessions_for("p", "work", "ai-p-claude-default-1\t/repo").is_empty());
        let directory = tempdir().unwrap();
        let fake = directory.path().join("fake ' claude");
        fs::write(
            &fake,
            "#!/bin/sh\ntest \"$NACRE_AI_CLAUDE_TMUX_CHILD\" = 1 || exit 99\nprintf '%s\\0' \"$@\"\nexit 37\n",
        )
        .unwrap();
        fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();
        let id = "7b7db928-7582-4a1e-91b2-e6b601ca8a2d";
        let command = tmux_child(
            &fake.to_string_lossy(),
            "resume",
            "project ' one",
            "/my repo/with ' quote",
            "work account",
            Some(id),
            true,
        );
        let mut process = Command::new("/bin/sh")
            .arg("-c")
            .arg(command)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        process.stdin.take().unwrap().write_all(b"\n").unwrap();
        let output = process.wait_with_output().unwrap();
        assert_eq!(output.status.code(), Some(37));
        let expected = [
            "nacre-ai-claude",
            "resume",
            "--project",
            "project ' one",
            "--path",
            "/my repo/with ' quote",
            "--account",
            "work account",
            "--thread-id",
            id,
            "--chat-directory",
        ]
        .join("\0");
        let expected = format!("{expected}\0");
        assert!(output.stdout.starts_with(expected.as_bytes()));
        let prompt = crate::i18n::tr(
            "ai.ui.could-not-open-the-task-press-enter-to-return",
            "Could not open the task. Press Enter to return. ",
        );
        assert!(output
            .stdout
            .windows(prompt.len())
            .any(|part| part == prompt.as_bytes()));
    }

    #[test]
    fn handoff_exact_and_roster_fork_and_orphan_worktree_contracts_hold() {
        let original = "7b7db928-7582-4a1e-91b2-e6b601ca8a2d";
        let agents = vec![
            json!({"id":"bg-exact","kind":"background","sessionId":original}),
            json!({"id":"bg-fork","kind":"background","sessionId":"forked"}),
            json!({"id":"interactive","kind":"interactive","sessionId":original}),
        ];
        let roster = json!({"workers":{"bg-fork":{"dispatch":{"launch":{"sessionId":format!("/projects/{original}.jsonl")}}}}});
        assert_eq!(
            background_agent_id(&agents, &roster, original).as_deref(),
            Some("bg-exact")
        );
        assert_eq!(
            background_agent_id(&agents[1..], &roster, original).as_deref(),
            Some("bg-fork")
        );
        let args = worktree_args(
            Path::new("/repo"),
            Path::new("/private/tree"),
            "task",
            false,
        );
        assert!(args.contains(&"--orphan".to_owned()));
        assert!(args
            .windows(2)
            .any(|pair| pair[0] == "-b" && pair[1] == "claude/task"));
        let existing = worktree_args(Path::new("/repo"), Path::new("/private/tree"), "task", true);
        assert!(!existing.contains(&"--orphan".to_owned()));
    }
}

#[cfg(test)]
mod capture_tests {
    use super::*;
    #[test]
    fn drains_more_than_a_pipe_buffer_and_rejects_excess_output() {
        let mut command = Command::new("python3");
        command
            .args(["-c", "print('x'*131072)"])
            .env_clear()
            .env("PATH", "/usr/bin:/bin");
        let output = bounded_output(command, Duration::from_secs(2)).unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout.len(), 131073);
        let mut oversized = Command::new("python3");
        oversized
            .args(["-c", "print('x'*2097152)"])
            .env_clear()
            .env("PATH", "/usr/bin:/bin");
        assert!(bounded_output(oversized, Duration::from_secs(2)).is_none());
    }
}

#[cfg(test)]
mod upstream_contracts {
    use super::*;
    #[test]
    fn main_chain_excludes_old_fork_and_keeps_compaction_and_parallel_text() {
        let root = "11111111-1111-4111-8111-111111111111";
        let old = "22222222-2222-4222-8222-222222222222";
        let current = "33333333-3333-4333-8333-333333333333";
        let compact = "44444444-4444-4444-8444-444444444444";
        let sibling = "55555555-5555-4555-8555-555555555555";
        let rows = vec![
            json!({"uuid":root,"parentUuid":null,"type":"user","message":{"content":"Question"}}),
            json!({"uuid":old,"parentUuid":root,"type":"assistant","message":{"content":"Abandoned answer","id":"old-response"}}),
            json!({"uuid":sibling,"parentUuid":root,"type":"assistant","message":{"content":"Parallel text","id":"response"}}),
            json!({"uuid":current,"parentUuid":root,"type":"assistant","message":{"content":"Current answer","id":"response"}}),
            json!({"uuid":compact,"parentUuid":current,"type":"user","isCompactSummary":true,"message":{"content":"Compacted context"}}),
        ];
        let visible = message_rows(&rows, root);
        assert_eq!(
            visible
                .iter()
                .map(|row| row["text"].as_str().unwrap())
                .collect::<Vec<_>>(),
            [
                "Question",
                "Parallel text",
                "Current answer",
                "Compacted context"
            ]
        );
    }
    #[test]
    fn long_project_paths_and_first_prompt_follow_upstream_shapes() {
        let path = format!("/{}", "a".repeat(250));
        let name = sanitized(&path);
        assert!(name.len() > 200 && name.len() < 210);
        let temp = tempfile::tempdir().unwrap();
        let projects = temp.path().join("projects");
        let other_hash = projects.join(format!("{}-bunhash", &name[..200]));
        fs::create_dir_all(&other_hash).unwrap();
        assert_eq!(project_directory(temp.path(), Path::new(&path)), other_hash);
        let prompts = vec![
            json!({"type":"user","message":{"content":"<command-name>/help</command-name>"}}),
            json!({"type":"user","message":{"content":"<xml> is user text"}}),
        ];
        assert_eq!(
            first_prompt(&prompts).as_deref(),
            Some("<xml> is user text")
        );
        assert_eq!(first_prompt(&prompts[..1]).as_deref(), Some("/help"));
        assert_eq!(
            title_from(&[json!({"summary":"Older","lastPrompt":"Newest"})]).as_deref(),
            Some("Newest")
        );
    }
}

#[cfg(test)]
mod file_limits {
    use super::*;
    #[test]
    fn oversized_linked_and_non_regular_session_files_are_refused() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("synthetic.jsonl");
        fs::File::create(&path)
            .unwrap()
            .set_len(MAX_FILE + 1)
            .unwrap();
        assert!(read_file(&path).is_err());
        fs::write(&path, "synthetic marker").unwrap();
        assert!(read_file_limited(&path, 1).is_err());
        let hardlink = temp.path().join("hardlink");
        fs::hard_link(&path, &hardlink).unwrap();
        assert!(read_file(&path).is_err());
        fs::remove_file(hardlink).unwrap();
        let link = temp.path().join("link");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(read_file(&link).is_err());
        assert!(read_file(temp.path()).is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), "synthetic marker");
    }
    #[test]
    fn transcripts_above_the_whole_file_limit_keep_head_and_tail_records() {
        use std::io::Write;
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("long.jsonl");
        let mut file = fs::File::create(&path).unwrap();
        file.write_all(b"{\"first\":true}\n").unwrap();
        // A sparse middle far beyond MAX_FILE (no disk cost).
        file.set_len(MAX_FILE + TAIL_WINDOW + 1024).unwrap();
        let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(b"\n{\"last\":true}\n").unwrap();
        assert_eq!(
            jsonl(&path),
            vec![json!({"first":true}), json!({"last":true})]
        );
        // The whole-file reader keeps refusing oversized files.
        assert!(read_file(&path).is_err());
    }
    #[test]
    fn oversized_records_are_skipped_without_hiding_later_valid_rows() {
        use std::io::Write;
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("synthetic.jsonl");
        fs::File::create(&path)
            .unwrap()
            .set_len(MAX_LINE as u64 + 1)
            .unwrap();
        fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(b"\n{\"publicFixture\":true}\n")
            .unwrap();
        assert_eq!(jsonl(&path), vec![json!({"publicFixture":true})]);
    }
}
