//! Read-only availability for AI software; never bootstrap an uninspected repository.
use crate::{menu_registry::which, paths::Paths, process};
use serde_json::{json, Value};
use std::{fs, path::Path, process::Command, time::Duration};
fn official_chatgpt_metadata(text: &str) -> bool {
    let fields = text
        .lines()
        .filter_map(|line| line.split_once(':'))
        .map(|(k, v)| (k.trim(), v.trim()))
        .collect::<std::collections::BTreeMap<_, _>>();
    fields.get("Name") == Some(&"chatgpt")
        && fields.get("URL").is_some_and(|url| {
            *url == "https://openai.com"
                || *url == "https://chatgpt.com"
                || url.starts_with("https://openai.com/")
                || url.starts_with("https://chatgpt.com/")
        })
}
/// `pacman -Si` parses every sync database (~150 ms CPU at each login), so its answer is kept until
/// one of them is replaced (the sync directory's mtime). A query that did not finish is not kept.
fn cached(file: &Path, stamp: Option<u128>, query: impl FnOnce() -> Option<bool>) -> bool {
    let key = stamp.map(|stamp| stamp.to_string());
    let kept = key.as_ref().and_then(|key| {
        let text = fs::read_to_string(file).ok()?;
        let (at, answer) = text.split_once(' ')?;
        (at == key).then_some(answer == "1")
    });
    if let Some(answer) = kept {
        return answer;
    }
    let Some(answer) = query() else { return false };
    if let (Some(key), Some(dir)) = (key, file.parent()) {
        let _ = fs::create_dir_all(dir)
            .and_then(|()| fs::write(file, format!("{key} {}", u8::from(answer))));
    }
    answer
}
pub fn snapshot(paths: &Paths) -> Value {
    let package = which("pacman").is_some() && {
        let stamp = fs::metadata("/var/lib/pacman/sync")
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|age| age.as_nanos());
        cached(&paths.cache.join("software/chatgpt-package"), stamp, || {
            let mut command = Command::new("pacman");
            command
                .args(["-Si", "chatgpt"])
                .env("LC_ALL", "C")
                .current_dir(&paths.home);
            process::capture(command, None, Duration::from_secs(3))
                .ok()
                .map(|output| {
                    output.status.success()
                        && official_chatgpt_metadata(&String::from_utf8_lossy(&output.stdout))
                })
        })
    };
    let web_apps = [
        "google-chrome-stable",
        "google-chrome",
        "chromium",
        "chromium-browser",
        "brave",
        "brave-browser",
    ]
    .iter()
    .any(|p| which(p).is_some());
    json!({"chatgptPackage":package,"webApps":web_apps,"terminal":which("kitty").is_some()})
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_answer_is_kept_until_the_sync_databases_change() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("software/chatgpt-package");
        assert!(cached(&file, Some(1), || Some(true)));
        assert!(cached(&file, Some(1), || unreachable!("kept")));
        assert!(
            !cached(&file, Some(2), || Some(false)),
            "a new sync asks again"
        );
        assert!(!cached(&file, Some(3), || None), "an unfinished query");
        assert!(cached(&file, Some(3), || Some(true)), "was not kept");
        assert!(cached(&file, None, || Some(true)));
        assert!(!cached(&file, None, || Some(false)), "no stamp, no cache");
    }
    #[test]
    fn desktop_package_is_not_confused_with_a_community_cli() {
        assert!(official_chatgpt_metadata(
            "Name : chatgpt\nURL : https://openai.com/chatgpt\n"
        ));
        assert!(!official_chatgpt_metadata(
            "Name : chatgpt-bin\nURL : https://github.com/j178/chatgpt\n"
        ));
        assert!(!official_chatgpt_metadata(
            "Name : chatgpt\nURL : https://openai.com.attacker.example/\n"
        ));
    }
}
