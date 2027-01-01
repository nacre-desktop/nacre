//! Shared account-independent primitives and small AI command wrappers.
use crate::{Error, Result};
use chrono::{DateTime, Local, Utc};
use clap::Parser;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    env, fs,
    io::{Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::PathBuf,
};
use unicode_casefold::UnicodeCaseFold;

fn home() -> Result<PathBuf> {
    Ok(PathBuf::from(env::var_os("HOME").ok_or("HOME is not set")?))
}
fn error(message: impl Into<String>) -> Error {
    message.into().into()
}

/// General chat also lists chats started by hand in the home folder, such as those
/// from before Nacre was installed. `None` unless `chats` is Nacre's own folder.
pub(crate) fn general_chat_home(chats: &std::path::Path) -> Option<PathBuf> {
    chats
        .ends_with(".local/share/nacre/ai/chats")
        .then(|| chats.ancestors().nth(5).map(PathBuf::from))
        .flatten()
}

pub fn slug(value: &str) -> String {
    let slug = value
        .case_fold()
        .collect::<String>()
        .chars()
        .map(|c| {
            if c.is_ascii_lowercase() || c.is_ascii_digit() {
                c
            } else {
                '-'
            }
        })
        .collect::<String>()
        .split('-')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    slug.chars().take(70).collect()
}

pub fn one(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(180)
        .collect()
}

/// Resolve projects whose id, label, or aliases occur as whole words in a query.
pub fn resolve_context(query: &str, registry: &Value) -> Value {
    let folded = query.case_fold().collect::<String>();
    let projects: Vec<Value> = registry
        .get("projects")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|project| {
            let aliases = [project.get("id"), project.get("label")]
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .chain(
                    project
                        .get("aliases")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str),
                )
                .chain(
                    project
                        .get("brain")
                        .and_then(|b| b.get("aliases"))
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str),
                );
            let matches: Vec<String> = aliases
                .filter(|alias| whole_word_match(&folded, &alias.case_fold().collect::<String>()))
                .map(str::to_owned)
                .collect();
            let mut row = serde_json::Map::new();
            for key in [
                "id",
                "label",
                "path",
                "host",
                "build_host",
                "build_path",
                "task_sources",
            ] {
                if let Some(value) = project.get(key) {
                    row.insert(key.into(), value.clone());
                }
            }
            row.insert("matches".into(), json!(matches));
            Value::Object(row)
        })
        .collect();
    let matched: Vec<Value> = projects
        .iter()
        .filter(|p| {
            p.get("matches")
                .and_then(Value::as_array)
                .is_some_and(|m| !m.is_empty())
        })
        .cloned()
        .collect();
    json!({"matched":matched,"projects":projects,"ambiguous":matched.len()>1,"instruction":"Read repository instructions before editing. Use isolated local worktrees; heavy builds use build_host/build_path and exact changes in isolated remote tmux worktrees. No match is not permission to invent a repository. Multiple matches may be legitimate cross-project work; clarify only if target is unclear."})
}
fn whole_word_match(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    haystack.match_indices(needle).any(|(start, text)| {
        let end = start + text.len();
        let boundary = |c: Option<char>| {
            c.is_none_or(|v| {
                use unicode_general_category::{get_general_category, GeneralCategory::*};
                // Python's \w is letters, numbers and underscore, excluding marks.
                v != '_'
                    && !matches!(
                        get_general_category(v),
                        UppercaseLetter
                            | LowercaseLetter
                            | TitlecaseLetter
                            | ModifierLetter
                            | OtherLetter
                            | DecimalNumber
                            | LetterNumber
                            | OtherNumber
                    )
            })
        };
        boundary(haystack[..start].chars().next_back()) && boundary(haystack[end..].chars().next())
    })
}
/// The owner opt-in is true only for a literal JSON boolean true.
pub fn full_access() -> bool {
    let Ok(home) = home() else { return false };
    crate::state::read(&home.join(".config/nacre/profile.json"), json!({}))
        .ok()
        .and_then(|profile| profile.get("aiFullAccess").and_then(Value::as_bool))
        == Some(true)
}

fn valid_account(account: &str) -> bool {
    let mut chars = account.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphanumeric())
        && account.len() <= 48
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn preferences() -> Result<Value> {
    let path = env::var_os("NACRE_AI_SETTINGS")
        .map(PathBuf::from)
        .unwrap_or(home()?.join(".config/nacre/ai/settings.json"));
    crate::state::read_as(&path, Some(crate::state::by_id("ai-settings")?), json!({}))
}

pub fn default_assistant() -> Result<String> {
    let data = preferences()?;
    Ok(
        match data.get("default_assistant").and_then(Value::as_str) {
            Some("claude") => "claude",
            Some("codex") => "codex",
            _ => installed_assistant(|name| crate::ai_claude::executable(name).is_some()),
        }
        .into(),
    )
}

/// Without a saved choice: Codex, unless only Claude Code is installed.
fn installed_assistant(installed: impl Fn(&str) -> bool) -> &'static str {
    if !installed("codex") && installed("claude") {
        "claude"
    } else {
        "codex"
    }
}

pub fn effective_account(agent: &str, override_account: Option<&str>) -> Result<String> {
    if !["codex", "claude"].contains(&agent) {
        return Err(error("Invalid agent"));
    }
    let data = if override_account.is_none() {
        preferences()?
    } else {
        json!({})
    };
    if data
        .get("accounts")
        .is_some_and(|accounts| !accounts.is_object())
    {
        return Err(error("Invalid account settings"));
    }
    let account = match override_account {
        Some(value) => value,
        None => data
            .get("accounts")
            .and_then(|accounts| accounts.get(agent))
            .map(|value| value.as_str().ok_or("Invalid account"))
            .transpose()?
            .unwrap_or(""),
    };
    if !account.is_empty() && !valid_account(account) {
        return Err(error("Invalid account"));
    }
    Ok(account.into())
}

/// Return the selected provider home, repairing its directory mode without inspecting its contents.
pub fn account_home(agent: &str, account: Option<&str>) -> Result<PathBuf> {
    let home = home()?;
    let account = account.unwrap_or("");
    if !account.is_empty() && !valid_account(account) {
        return Err(error("Invalid account"));
    }
    let path = match (agent, account.is_empty()) {
        ("codex", true) => home.join(".codex"),
        ("codex", false) => home.join(".local/share/nacre/ai/accounts").join(account),
        ("claude", true) => home.join(".claude"),
        ("claude", false) => home
            .join(".local/share/nacre/ai/claude-accounts")
            .join(account),
        _ => return Err(error("Invalid agent")),
    };
    if !account.is_empty() {
        reject_symlink_chain(&path)?;
        // Claude creates its own missing profile when launched, under umask 077.
        if agent == "claude" && !path.exists() {
            return Ok(path);
        }
        let parent = path.parent().ok_or("Missing account directory")?;
        fs::create_dir_all(parent)?;
        reject_symlink_chain(parent)?;
        let lock = fs::OpenOptions::new()
            .read(true)
            .append(true)
            .create(true)
            .mode(0o600)
            .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK)
            .open(parent.join(format!(".nacre-account-{account}.lock")))?;
        let metadata = lock.metadata()?;
        if !metadata.is_file() || metadata.nlink() != 1 {
            return Err(error("Linked or non-regular account lock"));
        }
        lock.set_permissions(fs::Permissions::from_mode(0o600))?;
        rustix::fs::flock(&lock, rustix::fs::FlockOperation::LockExclusive)?;
        let existed = path.exists();
        fs::create_dir_all(&path)?;
        reject_symlink_chain(&path)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
        if agent == "codex" {
            if !existed {
                crate::ai_wrappers::initialize_new_account(&path)?;
            }
            let guidance = path.join("AGENTS.md");
            let canonical = home.join(".codex/AGENTS.md");
            if fs::symlink_metadata(&guidance).is_err() && canonical.exists() {
                std::os::unix::fs::symlink(canonical, guidance)?;
            }
        }
    } else if path.exists() || fs::symlink_metadata(&path).is_ok() {
        reject_symlink_chain(&path)?;
        if !fs::metadata(&path)?.is_dir() {
            return Err(error("Provider home is not a directory"));
        }
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(path)
}

pub(crate) fn reject_symlink_chain(path: &std::path::Path) -> Result<()> {
    for component in path.ancestors() {
        if fs::symlink_metadata(component).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
            return Err(error("Symlinked AI account paths are not supported"));
        }
    }
    Ok(())
}

/// Apply the private creation mask immediately before launching an AI provider.
pub fn prepare_provider_launch() {
    let _ = nix::sys::stat::umask(nix::sys::stat::Mode::from_bits_truncate(0o077));
}

pub(crate) fn launch_failure_prompt() -> String {
    crate::i18n::tr(
        "ai.ui.could-not-open-the-task-press-enter-to-return",
        "Could not open the task. Press Enter to return. ",
    )
}

/// tmux clients can exit successfully after a failed pane; hold inside the pane.
pub(crate) fn hold_failed_tmux_command(command: &str) -> String {
    let quote = |text: &str| format!("'{}'", text.replace('\'', "'\\''"));
    // Keep the provider's process group foreground so tmux observes its cwd.
    let script = format!(
        "if [ -t 0 ]; then set -m; fi; {command} || {{ nacre_ai_status=$?; printf '\\n%s' {}; IFS= read -r nacre_ai_reply; exit \"$nacre_ai_status\"; }}",
        quote(&launch_failure_prompt())
    );
    format!("/bin/sh -c {}", quote(&script))
}

/// The tmux pane option that holds what a Claude chat is doing: `working`, `waiting` or `done`.
pub(crate) const CHAT_STATE: &str = "@nacre_state";

/// A Claude chat's tmux options: no status line, mouse on, and the terminal's title follows the pane title Claude sets
/// ("✳ <session title>", a spinner glyph while it works) without that glyph, so it changes only with the session title.
/// While the chat asks something, the title starts with that (`CHAT_STATE`), so the overview shows which chat needs the
/// user. A finished reply is not marked (the owner, 31 Dec).
/// `fallback` stands in for the pane's default title (the host name) until Claude sets one.
pub(crate) fn claude_tmux_options(session: &str, fallback: &str) -> Vec<String> {
    let title = format!(
        "#{{?#{{==:#{{{CHAT_STATE}}},waiting}},◆ Needs you · ,}}\
         #{{?#{{==:#{{pane_title}},#{{host}}}},{fallback},#{{s/^[^0-9A-Za-z]+ +//:pane_title}}}}"
    );
    [
        ("status", "off"),
        ("mouse", "on"),
        ("set-titles", "on"),
        ("set-titles-string", title.as_str()),
    ]
    .into_iter()
    .flat_map(|(name, value)| [";", "set-option", "-t", session, name, value].map(String::from))
    .collect()
}

/// Resolve Codex's configured shared SQLite history directory without reading databases.
pub fn shared_history_home() -> Result<PathBuf> {
    let home = home()?;
    let config = read_codex_config(&home.join(".codex"))?.unwrap_or_default();
    let parsed: toml::Value =
        toml::from_str(&config).map_err(|_| error("Invalid Codex configuration"))?;
    let found = parsed
        .get("sqlite_home")
        .and_then(toml::Value::as_str)
        .filter(|v| !v.is_empty())
        .map(str::to_owned);
    let path = found
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".codex"));
    let path = if path == std::path::Path::new("~") {
        home.clone()
    } else if path.starts_with("~/") {
        home.join(path.strip_prefix("~/").unwrap_or(&path))
    } else if path.is_absolute() {
        path
    } else {
        env::current_dir()?.join(path)
    };
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    for ancestor in normalized.ancestors() {
        if let Ok(real) = fs::canonicalize(ancestor) {
            return Ok(real.join(normalized.strip_prefix(ancestor)?));
        }
    }
    Ok(normalized)
}

/// Read only the provider configuration, with no link traversal or payload-bearing errors.
pub fn read_codex_config(profile: &std::path::Path) -> Result<Option<String>> {
    let file = match fs::OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK)
        .open(profile.join("config.toml"))
    {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(error("Could not read Codex configuration")),
    };
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.nlink() != 1 || metadata.len() > 1_048_576 {
        return Err(error(
            "Linked, non-regular or oversized Codex configuration",
        ));
    }
    let mut text = String::new();
    file.take(1_048_577)
        .read_to_string(&mut text)
        .map_err(|_| error("Could not read Codex configuration"))?;
    if text.len() > 1_048_576 {
        return Err(error("Oversized Codex configuration"));
    }
    Ok(Some(text))
}

/// Return only environment deltas; inherited values (which may contain secrets) are never serialized.
pub fn environment_delta(agent: &str, account: Option<&str>) -> Result<Value> {
    let home = account_home(agent, account)?;
    let mut set = BTreeMap::new();
    match agent {
        "codex" => {
            if account.is_some_and(|a| !a.is_empty()) {
                set.insert("CODEX_HOME", home.display().to_string());
            }
        }
        "claude" => {
            set.insert("CLAUDE_CONFIG_DIR", home.display().to_string());
        }
        _ => return Err(error("Invalid agent")),
    }
    Ok(json!({"set":set,"unset":[]}))
}

pub fn local_environment_delta(account: Option<&str>) -> Result<Value> {
    let selected = effective_account("codex", account)?;
    let account = Some(selected.as_str());
    let mut delta = environment_delta("codex", account)?;
    delta["set"]["CODEX_HOME"] = json!(account_home("codex", account)?.display().to_string());
    delta["unset"] = json!(["NACRE_AI_HISTORY_HOME"]);
    delta["account"] = json!(selected);
    Ok(delta)
}

fn projects_path() -> Result<PathBuf> {
    Ok(env::var_os("NACRE_AI_PROJECTS")
        .map(PathBuf::from)
        .unwrap_or(home()?.join(".config/nacre/ai/projects.json")))
}
fn context(args: &[String]) -> Result<i32> {
    let end = args
        .iter()
        .position(|arg| arg == "--")
        .unwrap_or(args.len());
    if args[..end].iter().any(|arg| arg == "-h" || arg == "--help") {
        print!(
            "usage: nacre-ai-context [-h] [query ...]\n\nResolve conversation context without selecting or executing a project.\n\npositional arguments:\n  query\n\noptions:\n  -h, --help  show this help message and exit\n"
        );
        return Ok(0);
    }
    if args[..end].iter().any(|arg| arg.starts_with('-')) {
        return Ok(2);
    }
    let query = args[..end]
        .iter()
        .chain(args.get(end + 1..).unwrap_or(&[]))
        .cloned()
        .collect::<Vec<_>>()
        .join(" ");
    let path = projects_path()?;
    let registry = if path.exists() {
        crate::state::read_as(&path, Some(crate::state::by_id("ai-projects")?), json!({}))?
    } else {
        json!({})
    };
    println!(
        "{}",
        serde_json::to_string_pretty(&resolve_context(&query, &registry))?
    );
    Ok(0)
}
fn memory(args: &[String]) -> Result<i32> {
    let args: Vec<String> = args
        .iter()
        .flat_map(|argument| {
            if argument.starts_with("--") {
                if let Some((option, value)) = argument.split_once('=') {
                    return vec![option.to_owned(), value.to_owned()];
                }
            }
            vec![argument.clone()]
        })
        .collect();
    let (mut kind, mut title, mut source, mut confidence) =
        ("inbox".to_owned(), None, None, "reported".to_owned());
    let (mut worlds, mut areas, mut topics) = (Vec::new(), Vec::new(), Vec::new());
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--kind" | "--title" | "--source" | "--confidence" | "--world" | "--area"
            | "--topic" => {
                let option = args[i].as_str();
                i += 1;
                let Some(value) = args.get(i).cloned() else {
                    return Ok(2);
                };
                match option {
                    "--kind" => kind = value,
                    "--title" => title = Some(value),
                    "--source" => source = Some(value),
                    "--confidence" => confidence = value,
                    "--world" => worlds.push(value),
                    "--area" => areas.push(value),
                    "--topic" => topics.push(value),
                    _ => unreachable!(),
                }
            }
            "slug" => {
                let request: Value =
                    serde_json::from_str(args.get(i + 1).ok_or("missing slug value")?)?;
                let value = request
                    .get("args")
                    .and_then(Value::as_array)
                    .and_then(|values| values.first())
                    .and_then(Value::as_str)
                    .ok_or("missing slug value")?;
                println!("{}", json!(slug(value)));
                return Ok(0);
            }
            "-h" | "--help" => {
                print!(
                    "usage: nacre-ai-memory [-h] --title TITLE --source SOURCE\n                       [--kind {{inbox,personal,projects,infrastructure,devices,runbooks,decisions,checkpoints}}]\n                       [--confidence {{verified,reported,unverified}}]\n                       [--world WORLD] [--area AREA] [--topic TOPIC]\n\nStore concise evidence and create discoverable, cross-project brain entities.\n\noptions:\n  -h, --help            show this help message and exit\n  --title TITLE\n  --source SOURCE\n  --kind {{inbox,personal,projects,infrastructure,devices,runbooks,decisions,checkpoints}}\n  --confidence {{verified,reported,unverified}}\n  --world WORLD\n  --area AREA\n  --topic TOPIC\n"
                );
                return Ok(0);
            }
            _ => return Ok(2),
        }
        i += 1;
    }
    if ![
        "inbox",
        "personal",
        "projects",
        "infrastructure",
        "devices",
        "runbooks",
        "decisions",
        "checkpoints",
    ]
    .contains(&kind.as_str())
        || !["verified", "reported", "unverified"].contains(&confidence.as_str())
    {
        return Ok(2);
    }
    let Some(title) = title else {
        return Ok(2);
    };
    let Some(source) = source else {
        return Ok(2);
    };
    let mut body = String::new();
    std::io::Read::read_to_string(&mut std::io::stdin(), &mut body)?;
    let mut raw_metadata = vec![title.as_str(), source.as_str(), body.as_str()];
    raw_metadata.extend(worlds.iter().map(String::as_str));
    raw_metadata.extend(areas.iter().map(String::as_str));
    raw_metadata.extend(topics.iter().map(String::as_str));
    crate::brain_data::validate_note(&raw_metadata.join("\n"))?;
    if body.trim().is_empty() {
        return Err(error("Memory is empty"));
    }
    let worlds = stable_unique(
        worlds
            .into_iter()
            .map(|value| one(&value))
            .filter(|value| !slug(value).is_empty())
            .collect(),
    );
    let topics = stable_unique(
        topics
            .into_iter()
            .map(|value| one(&value).replace(',', " "))
            .filter(|value| !slug(value).is_empty())
            .collect(),
    );
    let normalized_title = one(&title);
    let normalized_source = one(&source);
    let normalized_topics = topics;
    let world_json = python_json_array(&worlds)?;
    let topic_json = python_json_array(&normalized_topics)?;
    // Preserve existing capture fingerprints for commands without area options.
    let mut signature_values = vec![
        serde_json::to_string(&kind)?,
        serde_json::to_string(&normalized_title)?,
        serde_json::to_string(&normalized_source)?,
        serde_json::to_string(&confidence)?,
        world_json,
    ];
    if !areas.is_empty() {
        signature_values.push(python_json_array(&areas)?);
    }
    signature_values.extend([topic_json, serde_json::to_string(body.trim())?]);
    let signature_data = format!("[{}]", signature_values.join(", "));
    let signature = format!("{:x}", Sha256::digest(signature_data.as_bytes()));
    let root = crate::brain_data::root_path()?;
    let state = root.join(".brain-state");
    // The Python compatibility capture holds this claim while its native note
    // subprocess takes the vault locks. Share it to preserve cross-tool dedup.
    if fs::symlink_metadata(&state).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(error("Symlinked vault paths are not supported"));
    }
    fs::create_dir_all(&state)?;
    let claim = fs::OpenOptions::new()
        .read(true)
        .create(true)
        .append(true)
        .mode(0o600)
        .custom_flags(nix::libc::O_NOFOLLOW)
        .open(state.join(format!("capture-{signature}.lock")))?;
    if !claim.metadata()?.is_file() || claim.metadata()?.nlink() != 1 {
        return Err(error("Linked or non-regular memory claim"));
    }
    rustix::fs::flock(&claim, rustix::fs::FlockOperation::LockExclusive)?;
    let _vault_lock = crate::brain_git::acquire_vault_lock(&root)?;
    let record = state.join(format!("capture-{signature}.json"));
    if fs::symlink_metadata(&record).is_ok_and(|metadata| {
        metadata.file_type().is_symlink() || !metadata.is_file() || metadata.nlink() != 1
    }) {
        return Err(error("Linked or non-regular memory record"));
    }
    let mut feedback = None;
    let note = if record.exists() {
        let data = crate::state::read_strict(&record, json!({}))?;
        let stored = PathBuf::from(
            data.get("path")
                .and_then(Value::as_str)
                .ok_or("Invalid memory record")?,
        );
        let relative = stored
            .strip_prefix(&root)
            .map_err(|_| error("Memory record escapes the vault"))?;
        let validated = crate::brain_data::validate_note_path(&relative.to_string_lossy())?;
        let metadata = fs::symlink_metadata(&validated)?;
        if !metadata.is_file() || metadata.nlink() != 1 || metadata.mode() & 0o077 != 0 {
            return Err(error("Linked, non-regular, or non-private memory note"));
        }
        validated
    } else {
        let categories = crate::brain_registry::resolve_locked(
            &root,
            &normalized_title,
            &body,
            &worlds,
            &areas,
            &normalized_topics,
        )?;
        let note = crate::brain_data::write_categorized_note_locked(
            &root,
            &kind,
            &normalized_title,
            &normalized_source,
            &confidence,
            body.trim(),
            &categories,
        )?;
        feedback = Some(categories);
        crate::state::write(&record, &json!({"path":note}))?;
        fs::set_permissions(&record, fs::Permissions::from_mode(0o600))?;
        note
    };
    let header = crate::brain_discovery::header_fields(&fs::read_to_string(&note)?);
    let list = |key: &str| -> Vec<String> {
        header[key]
            .as_str()
            .unwrap_or("")
            .split(',')
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let categories = feedback.unwrap_or_else(|| crate::brain_registry::Categories {
        worlds: list("worlds"),
        areas: list("areas"),
        topics: list("topics"),
        review: list("review"),
        changes: Vec::new(),
    });
    crate::brain_data::category_feedback(&categories);
    println!(
        "{}",
        json!({"path":note,"worlds":categories.worlds,"areas":categories.areas,"topics":categories.topics,"review":categories.review,"category_changes":categories.changes})
    );
    Ok(0)
}
fn python_json_array(values: &[String]) -> Result<String> {
    Ok(format!(
        "[{}]",
        values
            .iter()
            .map(serde_json::to_string)
            .collect::<std::result::Result<Vec<_>, _>>()?
            .join(", ")
    ))
}

fn stable_unique(values: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    values
        .into_iter()
        .filter(|value| seen.insert(value.clone()))
        .collect()
}

pub fn number(value: &Value) -> bool {
    value.as_f64().is_some_and(f64::is_finite) && !value.is_boolean()
}
pub fn usage_snapshot(data: &Value) -> Value {
    let mut result = serde_json::Map::new();
    for key in ["five_hour", "seven_day"] {
        if let Some(window) = data
            .get("rate_limits")
            .and_then(|v| v.get(key))
            .and_then(Value::as_object)
        {
            let clean: serde_json::Map<String, Value> = window
                .iter()
                .filter(|(k, v)| {
                    ["used_percentage", "resets_at"].contains(&k.as_str()) && number(v)
                })
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            result.insert(key.into(), Value::Object(clean));
        }
    }
    let session: serde_json::Map<String, Value> = data
        .get("cost")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter(|(k, v)| ["total_cost_usd", "total_duration_ms"].contains(&k.as_str()) && number(v))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    result.insert("session".into(), Value::Object(session));
    result.insert("observed_at".into(), json!(Utc::now().to_rfc3339()));
    Value::Object(result)
}
fn read_private_json(path: &std::path::Path) -> Option<Value> {
    reject_symlink_chain(path).ok()?;
    let metadata = fs::symlink_metadata(path).ok()?;
    if !metadata.is_file() || metadata.nlink() != 1 || metadata.len() > 1_048_576 {
        return None;
    }
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

fn codex_usage(account: &str) -> Result<(Value, Value)> {
    let mut command = std::process::Command::new(home()?.join(".local/bin/codex"));
    if let Some(history) = env::var_os("NACRE_AI_HISTORY_HOME").filter(|value| !value.is_empty()) {
        command.args([
            "-c",
            &format!(
                "sqlite_home={}",
                serde_json::to_string(&history.to_string_lossy())?
            ),
        ]);
    }
    command.args(["app-server", "--stdio"]);
    command.env(
        "CODEX_HOME",
        account_home("codex", (!account.is_empty()).then_some(account))?,
    );
    prepare_provider_launch();
    crate::ai_rpc::usage(command, std::time::Duration::from_secs(8))
}
fn grouped(value: u64) -> String {
    let digits = value.to_string();
    let mut output = String::new();
    for (index, character) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            output.push(',');
        }
        output.push(character);
    }
    output
}

fn reset_time(value: &Value) -> String {
    value
        .as_f64()
        .and_then(|seconds| DateTime::from_timestamp(seconds as i64, 0))
        .map(|d| d.with_timezone(&Local).format("%a %H:%M").to_string())
        .unwrap_or_else(|| "unknown".into())
}
/// The structured window beside a usage row; `resetsMs` only when the provider gave one.
fn usage_window(label: &str, pct: f64, resets: &Value) -> Value {
    let mut window = json!({"label":label,"usedPercent":pct.clamp(0.0, 100.0)});
    if let Some(seconds) = resets.as_f64().filter(|s| s.is_finite() && *s >= 0.0) {
        window["resetsMs"] = json!((seconds * 1000.0) as u64);
    }
    window
}

#[derive(Parser)]
#[command(
    disable_help_flag = true,
    disable_version_flag = true,
    args_override_self = true
)]
struct UsageArguments {
    #[arg(value_parser = ["read", "capture"])]
    command: String,
    #[arg(long, default_value = "codex", value_parser = ["codex", "claude"])]
    agent: String,
    #[arg(long, default_value = "")]
    account: String,
    #[arg(long, default_value = "")]
    delegate: String,
}

fn usage(args: &[String]) -> Result<i32> {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print!(
            "usage: nacre-ai-usage [-h] {{read,capture}} [--agent {{codex,claude}}] [--account ACCOUNT] [--delegate DELEGATE]\n\nRead provider-supported quota data; capture Claude's native status-line data.\n\npositional arguments:\n  {{read,capture}}\n\noptions:\n  -h, --help            show this help message and exit\n  --agent {{codex,claude}}\n  --account ACCOUNT\n  --delegate DELEGATE\n"
        );
        return Ok(0);
    }
    if args.first().is_some_and(|command| command == "number") {
        let request: Value = serde_json::from_str(args.get(1).ok_or("missing numeric value")?)?;
        let value = request
            .get("args")
            .and_then(Value::as_array)
            .and_then(|values| values.first())
            .cloned()
            .unwrap_or(Value::Null);
        println!("{}", number(&value));
        return Ok(0);
    }
    let parsed = match UsageArguments::try_parse_from(
        std::iter::once("nacre-ai-usage").chain(args.iter().map(String::as_str)),
    ) {
        Ok(parsed) => parsed,
        Err(_) => return Ok(2),
    };
    let command = parsed.command.as_str();
    let agent = parsed.agent.as_str();
    let account = parsed.account.as_str();
    if !account.is_empty() && !valid_account(account) {
        if command == "capture" {
            return Ok(1);
        }
        println!("{}", json!({"rows":["Usage unavailable"]}));
        return Ok(0);
    }
    let root = home()?.join(".local/state/nacre/ai/usage");
    let path = root.join(format!(
        "claude-{}.json",
        if account.is_empty() {
            "default"
        } else {
            account
        }
    ));
    if command == "capture" {
        let mut input = String::new();
        let mut stdin = std::io::stdin().take(1_048_577);
        std::io::Read::read_to_string(&mut stdin, &mut input)?;
        if input.len() > 1_048_576 {
            return Err(error("Usage input exceeds 1 MiB"));
        }
        let snapshot = usage_snapshot(&serde_json::from_str(&input)?);
        reject_symlink_chain(&root)?;
        fs::create_dir_all(&root)?;
        reject_symlink_chain(&root)?;
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700))?;
        use std::os::unix::fs::OpenOptionsExt;
        let temp = root.join(format!(
            ".usage-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        let bytes = serde_json::to_vec(&snapshot)?;
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)?
            .write_all(&bytes)?;
        fs::set_permissions(&temp, fs::Permissions::from_mode(0o600))?;
        fs::rename(temp, path)?;
        if !parsed.delegate.is_empty() {
            let _ = crate::ai_rpc::delegate(
                &parsed.delegate,
                input.as_bytes(),
                std::time::Duration::from_secs(5),
            );
            return Ok(0);
        }
        let windows = ["five_hour", "seven_day"]
            .iter()
            .filter_map(|key| {
                snapshot
                    .get(key)
                    .and_then(|v| v.get("used_percentage"))
                    .and_then(Value::as_f64)
                    .map(|pct| format!("{} {}%", key.replace('_', " "), pct))
            })
            .collect::<Vec<_>>();
        println!(
            "Nacre · {}",
            if windows.is_empty() {
                "Claude".into()
            } else {
                windows.join(" · ")
            }
        );
        return Ok(0);
    }
    let label = if agent == "codex" {
        "Codex"
    } else {
        "Claude Code"
    };
    let mut rows = vec![format!(
        "{label} · {}",
        if account.is_empty() {
            "Default"
        } else {
            account
        }
    )];
    let mut windows = Vec::new();
    if agent == "claude" {
        let data = read_private_json(&path);
        let Some(data) = data else {
            rows.push("Not yet reported — available after a Claude response".into());
            println!("{}", json!({"rows":rows}));
            return Ok(0);
        };
        for (key, label) in [("five_hour", "5 hour"), ("seven_day", "7 day")] {
            if let Some(w) = data.get(key) {
                if let Some(pct) = w
                    .get("used_percentage")
                    .filter(|v| number(v))
                    .and_then(Value::as_f64)
                {
                    rows.push(format!(
                        "{label}: {}% used · resets {}",
                        pct,
                        reset_time(&w["resets_at"])
                    ));
                    windows.push(usage_window(label, pct, &w["resets_at"]));
                }
            }
        }
        if rows.len() == 1 {
            rows.push("Quota not exposed by this Claude session/account".into());
        }
        if let Some(cost) = data
            .pointer("/session/total_cost_usd")
            .filter(|v| number(v))
            .and_then(Value::as_f64)
        {
            rows.push(format!(
                "Session estimate: ${:.2} (not subscription billing)",
                cost
            ));
        }
        rows.push(format!(
            "Cached report: {} UTC",
            data.get("observed_at")
                .and_then(Value::as_str)
                .unwrap_or("unknown")
                .chars()
                .take(19)
                .collect::<String>()
        ));
    } else {
        match codex_usage(account) {
            Ok((data, summary)) => {
                let buckets = data
                    .get("rateLimitsByLimitId")
                    .filter(|v| !v.is_null())
                    .cloned()
                    .unwrap_or_else(
                        || json!({"codex":data.get("rateLimits").cloned().unwrap_or(Value::Null)}),
                    );
                if let Some(buckets) = buckets.as_object() {
                    for (ident, bucket) in buckets {
                        for key in ["primary", "secondary"] {
                            if let Some(window) = bucket.get(key) {
                                if let Some(pct) = window
                                    .get("usedPercent")
                                    .filter(|v| number(v))
                                    .and_then(Value::as_f64)
                                {
                                    let duration = window
                                        .get("windowDurationMins")
                                        .filter(|v| number(v))
                                        .and_then(Value::as_f64)
                                        .map(|m| format!("{}h", m / 60.0))
                                        .unwrap_or_else(|| key.into());
                                    rows.push(format!(
                                        "{ident} · {duration}: {pct}% used · resets {}",
                                        reset_time(&window["resetsAt"])
                                    ));
                                    windows.push(usage_window(
                                        &format!("{ident} · {duration}"),
                                        pct,
                                        &window["resetsAt"],
                                    ));
                                }
                            }
                        }
                    }
                }
                if rows.len() == 1 {
                    rows.push("Quota unavailable for this account/authentication mode".into());
                }
                if let Some(tokens) = summary
                    .pointer("/summary/lifetimeTokens")
                    .filter(|v| number(v))
                    .and_then(Value::as_u64)
                {
                    rows.push(format!("Reported lifetime tokens: {}", grouped(tokens)));
                }
            }
            Err(_) => rows.push("Usage unavailable — check login or try Refresh".into()),
        }
    }
    println!("{}", json!({"rows":rows,"windows":windows}));
    Ok(0)
}

fn optional_text<'a>(request: &'a Value, key: &str) -> Result<Option<&'a str>> {
    match request.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => Ok(Some(value)),
        _ => Err(error("Invalid AI core request")),
    }
}

pub fn run(args: &[String]) -> Result<i32> {
    let Some(command) = args.first().map(String::as_str) else {
        return Err(error("Expected an AI command"));
    };
    if command == "ai-core" {
        let mut input = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut input)?;
        let request: Value = serde_json::from_str(&input)?;
        let operation = request
            .get("operation")
            .and_then(Value::as_str)
            .ok_or("missing operation")?;
        let result = match operation {
            "full-access" => json!({"full_access":full_access()}),
            "default-assistant" => json!({"agent":default_assistant()?}),
            "effective-account" => {
                json!({"account":effective_account(optional_text(&request, "agent")?.unwrap_or("codex"), optional_text(&request, "override")?)?})
            }
            "local-environment" => local_environment_delta(optional_text(&request, "account")?)?,
            "environment" => environment_delta(
                optional_text(&request, "agent")?.unwrap_or("codex"),
                optional_text(&request, "account")?,
            )?,
            "shared-history-home" => json!({"path":shared_history_home()?.display().to_string()}),
            _ => return Err(error("Unknown AI core operation")),
        };
        println!("{}", serde_json::to_string(&result)?);
        return Ok(0);
    }
    match command {
        "nacre-ai-context" => context(&args[1..]),
        "nacre-ai-memory" => memory(&args[1..]),
        "nacre-ai-usage" => usage(&args[1..]),
        _ => Err(error("Unknown AI command")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Output};

    #[test]
    fn the_unset_assistant_is_one_that_is_installed() {
        assert_eq!(installed_assistant(|name| name == "claude"), "claude");
        assert_eq!(installed_assistant(|name| name == "codex"), "codex");
        assert_eq!(installed_assistant(|_| true), "codex");
        assert_eq!(installed_assistant(|_| false), "codex");
    }

    #[test]
    fn claude_title_drops_the_status_glyph_and_falls_back_until_claude_sets_one() {
        let options = claude_tmux_options("s", "New chat");
        assert!(options.windows(2).any(|pair| pair == ["set-titles", "on"]));
        assert!(options.windows(2).any(|pair| pair == ["status", "off"]));
        let format = options.last().unwrap().clone();
        // The format itself, in a private tmux server (skipped where tmux is missing; the option test above still runs).
        if !Command::new("tmux")
            .arg("-V")
            .output()
            .is_ok_and(|out| out.status.success())
        {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let tmux = |args: &[&str]| -> Output {
            Command::new("tmux")
                .env("TMUX_TMPDIR", dir.path())
                .env_remove("TMUX")
                .args(["-L", "nacre-title-test", "-f", "/dev/null"])
                .args(args)
                .output()
                .unwrap()
        };
        struct Server<'a>(&'a dyn Fn(&[&str]) -> Output);
        impl Drop for Server<'_> {
            fn drop(&mut self) {
                (self.0)(&["kill-server"]);
            }
        }
        assert!(tmux(&["new-session", "-d", "-s", "t", "sleep 60"])
            .status
            .success());
        let _server = Server(&tmux);
        let title = |pane: Option<&str>| {
            if let Some(pane) = pane {
                assert!(tmux(&["select-pane", "-t", "t", "-T", pane])
                    .status
                    .success());
            }
            let out = tmux(&["display-message", "-p", "-t", "t", &format]);
            String::from_utf8(out.stdout).unwrap().trim_end().to_owned()
        };
        assert_eq!(title(None), "New chat");
        for (pane, shown) in [
            ("✳ Bead lead", "Bead lead"),
            ("⠂ Bead lead", "Bead lead"),
            ("⠐  Bead lead", "Bead lead"),
            ("Bead lead", "Bead lead"),
            ("(draft) plan", "(draft) plan"),
            ("Øving ✳ plan", "Øving ✳ plan"),
        ] {
            assert_eq!(title(Some(pane)), shown, "{pane}");
        }
        for (state, shown) in [
            ("waiting", "◆ Needs you · Bead lead"),
            ("done", "Bead lead"),
            ("working", "Bead lead"),
        ] {
            assert!(tmux(&["set-option", "-p", "-t", "t", CHAT_STATE, state])
                .status
                .success());
            assert_eq!(title(Some("✳ Bead lead")), shown);
        }
    }
}
