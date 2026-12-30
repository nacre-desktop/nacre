// SPDX-License-Identifier: GPL-3.0-only
//! Notes an assistant or the user just found or wrote through `nacre-brain`, so the Brain app's
//! graph can light them up. Vault paths and times only, in the private state directory; the
//! list holds the last minute.
use crate::Result;
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// How long a note stays lit.
const SECONDS: u64 = 60;
/// Search hits recorded per search, and notes kept in all.
pub const HITS: usize = 8;
const KEPT: usize = 40;

fn file() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    home.is_absolute()
        .then(|| home.join(".local/state/nacre/brain/used.json"))
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}
/// `[path, time]` pairs of the last minute, newest first.
fn recent(file: &Path, now: u64) -> Vec<(String, u64)> {
    let value: Value = std::fs::read(file)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let pair = |v: &Value| Some((v[0].as_str()?.to_owned(), v[1].as_u64()?));
    let mut notes: Vec<_> = value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(pair)
        .filter(|(_, at)| *at <= now && now - at < SECONDS)
        .collect();
    notes.truncate(KEPT);
    notes
}
fn record_at(file: &Path, paths: &[String], now: u64) -> Result<()> {
    let mut notes: Vec<_> = paths.iter().map(|path| (path.clone(), now)).collect();
    notes.extend(
        recent(file, now)
            .into_iter()
            .filter(|(path, _)| !paths.contains(path)),
    );
    notes.truncate(KEPT);
    let parent = file.parent().ok_or("Invalid state path")?;
    std::fs::create_dir_all(parent)?;
    // A private (0600) temporary file, renamed into place.
    let mut next = tempfile::NamedTempFile::new_in(parent)?;
    write!(next, "{}", json!(notes))?;
    next.persist(file)?;
    Ok(())
}
/// Remember vault-relative `paths`. Only a view reads this, so a failure never stops the caller.
pub fn record(paths: &[String]) {
    if let Some(file) = file().filter(|_| !paths.is_empty()) {
        let _ = record_at(&file, paths, now());
    }
}
/// Vault-relative paths used in the last minute, newest first.
pub fn paths() -> Vec<String> {
    file()
        .map(|file| recent(&file, now()))
        .unwrap_or_default()
        .into_iter()
        .map(|(path, _)| path)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn used_notes_are_private_newest_first_and_fade_after_a_minute() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("brain/used.json");
        let of = |now| -> Vec<String> { recent(&file, now).into_iter().map(|n| n.0).collect() };
        assert!(of(100).is_empty(), "no file yet");
        record_at(&file, &["a.md".into(), "b.md".into()], 100).unwrap();
        record_at(&file, &["c.md".into(), "a.md".into()], 130).unwrap();
        assert_eq!(of(130), ["c.md", "a.md", "b.md"]);
        assert_eq!(of(165), ["c.md", "a.md"], "b was used a minute ago");
        assert!(of(190).is_empty());
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        std::fs::write(&file, "not json").unwrap();
        assert!(of(130).is_empty());
        let many: Vec<String> = (0..90).map(|i| format!("{i}.md")).collect();
        record_at(&file, &many, 200).unwrap();
        assert_eq!(of(200).len(), KEPT);
    }
}
